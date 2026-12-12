use std::path::Path;

use super::*;
use crate::project::Project;
use crate::{AudioStreamInfo, MediaInfo, VideoStreamInfo};

fn media(seconds: f64, video: bool, audio: bool) -> MediaInfo {
    MediaInfo {
        audio_streams: Vec::new(),
        duration: Time::from_secs_f64(seconds),
        still: false,
        video: video.then(|| VideoStreamInfo {
            codec: "h264".into(),
            width: 1280,
            height: 720,
            fps: FrameRate::new(30, 1),
            pixel_format: "yuv420p".into(),
            color: Default::default(),
            rotation: 0,
            mirrored: false,
            rotation_ignored: false,
            variable_frame_rate: false,
            alpha: false,
            alpha_undecodable: false,
        }),
        sequence: None,
        audio: audio.then(|| AudioStreamInfo {
            stream: 1,
            layout: None,
            channel_names: Vec::new(),
            codec: "aac".into(),
            sample_rate: 48_000,
            channels: 2,
        }),
    }
}

/// `a.mp4` has 10 s of video and audio, `music.mp3` 60 s of audio only.
fn check(tracks: &str) -> Result<Timeline, Vec<Issue>> {
    check_with("{}", tracks)
}

/// Like [`check`], with `compositions` too.
fn check_with(compositions: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
    let json = format!(
        r#"{{"version": 1,
                "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "assets": {{"a": {{"path": "a.mp4"}}, "music": {{"path": "music.mp3"}}, "gone": {{"path": "gone.mp4"}}}},
                "compositions": {compositions},
                "tracks": {tracks}}}"#
    );
    let project: Project = serde_json::from_str(&json).unwrap();
    resolve(&project, Path::new("/proj"), &mut |path| match path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
    {
        "a.mp4" => Ok(media(10.0, true, true)),
        "music.mp3" => Ok(media(60.0, false, true)),
        _ => Err("No such file or directory".into()),
    })
}

fn codes(result: Result<Timeline, Vec<Issue>>) -> Vec<(&'static str, String)> {
    result
        .unwrap_err()
        .into_iter()
        .map(|issue| (issue.code, issue.path))
        .collect()
}

#[test]
fn caption_words_are_checked_against_the_text_and_the_clip() {
    let words = |text: &str| {
        check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "t", "start": 0, "duration": 2, "text": {text}}}]}}]"#
        ))
    };
    // Words alone are the text; with content they are found in it.
    let timeline = words(
            r#"{"words": [{"text": "Hello", "start": 0, "end": 0.5}, {"text": "world\n", "start": 0.5, "end": 1.5},
                          {"text": "again", "start": 1.5, "end": 2.2}], "karaoke": {}}"#,
        )
        .unwrap();
    let Source::Text { text, .. } = &timeline.tracks[0].clips[0].source else {
        panic!("not text");
    };
    assert_eq!(text.content, "Hello world\nagain");
    assert!(
        words(r##"{"content": "Hi, you there", "words": [{"text": "you", "color": "#ff0000"}]}"##)
            .is_ok()
    );

    let found = |text: &str| codes(words(text));
    let at = |field: &str| format!("/tracks/0/clips/0/text/{field}");
    assert_eq!(
        found(r#"{"content": "one two", "words": [{"text": "two"}, {"text": "one"}]}"#),
        [("words_mismatch", at("words/1/text"))]
    );
    assert_eq!(
        found(
            r#"{"words": [{"text": "a", "start": 0, "end": 0.5}, {"text": "b", "start": 0.4, "end": 1}]}"#
        ),
        [("words_out_of_order", at("words/1/start"))]
    );
    assert_eq!(
        found(r#"{"words": [{"text": "a", "start": 0, "end": 0.5}, {"text": "b"}]}"#),
        [("word_times_missing", at("words/1"))]
    );
    assert_eq!(
        found(r#"{"words": [{"text": "a", "start": 0.5, "end": 0.4}]}"#),
        [("invalid_value", at("words/0/end"))]
    );
    assert_eq!(
        found(
            r#"{"words": [{"text": "a", "start": 0, "end": 1}, {"text": "b", "start": 2, "end": 3}]}"#
        ),
        [("word_outside_clip", at("words/1"))]
    );
    assert_eq!(
        found(
            r#"{"words": [{"text": "a"}], "karaoke": {"active_scale": 3, "unspoken_opacity": -1}}"#
        ),
        [
            ("missing_word_times", at("karaoke")),
            ("invalid_value", at("karaoke/active_scale")),
            ("invalid_value", at("karaoke/unspoken_opacity"))
        ]
    );
    assert_eq!(
        found(r#"{"content": "a b", "highlight": "a", "words": [{"text": "b", "size": 9}]}"#),
        [
            ("highlight_with_words", at("highlight")),
            ("invalid_value", at("words/0/size"))
        ]
    );
    assert_eq!(
        found(r#"{"words": []}"#),
        [("invalid_value", at("content"))]
    );
    let bad: Result<crate::project::Text, _> =
        serde_json::from_str(r#"{"words": [{"text": "a", "color": "red"}]}"#);
    assert!(bad.unwrap_err().to_string().contains("#rrggbb"));
}

#[test]
fn params_fill_the_words_of_a_caption() {
    let timeline = check_with(
            r#"{"caption": {"params": {"who": "you"}, "tracks": [{"id": "ct", "kind": "video", "clips": [
                {"id": "line", "start": 0, "duration": 2, "text": {"content": "hello ${who}",
                 "words": [{"text": "hello", "start": 0, "end": 0.5}, {"text": "${who}", "start": 0.5, "end": 1}],
                 "karaoke": {}}}]}]}}"#,
            r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "c", "composition": "caption", "params": {"who": "Ana"}, "start": 0, "duration": 2}]}]"#,
        )
        .unwrap();
    let Source::Composition(nested) = &timeline.tracks[0].clips[0].source else {
        panic!("not a composition");
    };
    let Source::Text { text, .. } = &nested.timeline.tracks[0].clips[0].source else {
        panic!("not text");
    };
    assert_eq!(
        (text.content.as_str(), text.words[1].text.as_str()),
        ("hello Ana", "Ana")
    );
    // Its words change what is on screen between the clip's edges.
    let mut changes = timeline.caption_changes();
    changes.sort_unstable();
    assert_eq!(changes, [0, 15, 30]);
}

/// A lower third: a band and a name over it for 4 s, with a sting.
const LOWER_THIRD: &str = r##"{"lower": {"params": {"name": "Name", "role": ""}, "tracks": [
        {"id": "lt_band", "kind": "video", "clips": [
            {"id": "band", "shape": {"size": [1, 0.2], "color": "#102030"}, "start": 0, "duration": 4}]},
        {"id": "lt_words", "kind": "video", "clips": [
            {"id": "name", "text": {"content": "${name}\n${role}", "highlight": "${name}"}, "start": 0.5, "duration": 3.5}]},
        {"id": "lt_sound", "kind": "audio", "clips": [
            {"id": "sting", "asset": "music", "start": 0, "duration": 1}]}]}}"##;

#[test]
fn a_clip_plays_a_composition_with_its_own_params() {
    let timeline = check_with(
            LOWER_THIRD,
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "duration": 10}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "ana", "composition": "lower", "params": {"name": "Ana"}, "start": 1, "duration": 4},
                    {"id": "luis", "composition": "lower", "params": {"name": "Luis", "role": "CTO"},
                     "start": 6, "in": 1, "duration": 2, "mute": true}]},
                {"id": "a1", "kind": "audio", "clips": [
                    {"id": "only_sound", "composition": "lower", "start": 0, "duration": 1}]}]"#,
        )
        .unwrap();
    assert_eq!(timeline.frames, 300);
    let words = |clip: &Clip| {
        let Source::Composition(nested) = &clip.source else {
            panic!("{} plays no composition", clip.id);
        };
        let Source::Text { text, .. } = &nested.timeline.tracks[1].clips[0].source else {
            panic!("not text");
        };
        (text.content.clone(), text.highlight.clone().unwrap())
    };
    let (ana, luis) = (&timeline.tracks[1].clips[0], &timeline.tracks[1].clips[1]);
    assert_eq!(words(ana), ("Ana\n".to_string(), "Ana".to_string()));
    assert_eq!(words(luis), ("Luis\nCTO".to_string(), "Luis".to_string()));
    assert!(ana.shows_picture() && ana.plays_audio());
    assert!(luis.shows_picture() && !luis.plays_audio(), "muted");
    let sound = &timeline.tracks[2].clips[0];
    assert!(!sound.shows_picture() && sound.plays_audio());

    // Frame 190 is 10 frames into luis, which starts 1 s into the
    // composition: frame 40 of it.
    let (nested, inside) = luis.nested(190).unwrap();
    assert_eq!(
        (nested.id.as_str(), inside, nested.timeline.frames),
        ("lower", 40, 120)
    );
    // It has a second of the composition before its in and one after
    // its end to play in a transition.
    assert_eq!(luis.spare(timeline.fps), (Some(1.0), Some(1.0)));
    assert_eq!(ana.spare(timeline.fps), (Some(0.0), Some(0.0)));

    // What is on screen changes where the clips inside begin and end,
    // seen from the timeline: name comes in half a second into ana.
    let mut edges = timeline.edges(true);
    edges.sort_unstable();
    edges.dedup();
    assert_eq!(edges, [0, 30, 45, 150, 180, 240, 300]);
    // The composition itself is kept as it plays with its own params.
    assert_eq!(timeline.compositions["lower"].frames, 120);
    assert_eq!(timeline.all_clips().len(), 4 + 3 * 3);
}

#[test]
fn compositions_are_validated_where_they_are_defined_and_where_they_are_played() {
    let found = codes(check_with(
        r#"{"empty": {},
                "loop": {"tracks": [{"id": "l", "kind": "video", "clips": [
                    {"id": "again", "composition": "outer", "start": 0, "duration": 1}]}]},
                "outer": {"tracks": [{"id": "o", "kind": "video", "clips": [
                    {"id": "inner", "composition": "loop", "start": 0, "duration": 1}]}]},
                "words": {"params": {"title": "Title"}, "tracks": [{"id": "w", "kind": "video", "duck": {"under": ["v"]}, "clips": [
                    {"id": "typo", "text": {"content": "${titel}"}, "start": 0, "duration": 2},
                    {"id": "c1", "text": {"content": "${title}"}, "start": 2, "duration": 2}]}]},
                "card": {"params": {"title": "Title"}, "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "line", "text": {"content": "${title}"}, "start": 0, "duration": 2}]}]}}"#,
        r#"[{"id": "v", "kind": "video", "clips": [
                    {"id": "c1", "composition": "nope", "start": 0, "duration": 1},
                    {"id": "c2", "composition": "card", "start": 1, "duration": 3},
                    {"id": "c3", "composition": "card", "start": 4, "duration": 1, "speed": 2, "params": {"titel": "x"}},
                    {"id": "c4", "composition": "card", "start": 5, "duration": 1, "params": {"title": " "}},
                    {"id": "c5", "composition": "card", "asset": "a", "start": 6, "duration": 1},
                    {"id": "c6", "asset": "a", "start": 7, "duration": 1, "params": {"title": "x"}},
                    {"id": "c7", "composition": "outer", "start": 8, "duration": 1},
                    {"id": "c8", "composition": "card", "start": 9, "duration": 1, "crop": [0, 0, 0.5, 1], "radius": 0.1}]},
                {"id": "a", "kind": "audio", "clips": [
                    {"id": "c9", "composition": "card", "start": 0, "duration": 1}]}]"#,
    ));
    let at = |path: &str| path.to_string();
    assert_eq!(
        found,
        [
            (
                "composition_cycle",
                at("/compositions/outer/tracks/0/clips/0/composition")
            ),
            ("empty_composition", at("/compositions/empty/tracks")),
            (
                "unknown_param",
                at("/compositions/words/tracks/0/clips/0/text/content")
            ),
            ("invalid_value", at("/compositions/words/tracks/0/duck")),
            ("duplicate_id", at("/tracks/0/id")),
            ("duplicate_id", at("/tracks/0/clips/0/id")),
            ("unknown_composition", at("/tracks/0/clips/0/composition")),
            ("source_overrun", at("/tracks/0/clips/1/duration")),
            ("invalid_value", at("/tracks/0/clips/2/speed")),
            ("unknown_param", at("/tracks/0/clips/2/params/titel")),
            ("invalid_value", at("/tracks/0/clips/3/params")),
            ("invalid_clip", at("/tracks/0/clips/4")),
            ("invalid_value", at("/tracks/0/clips/5/params")),
            ("missing_stream", at("/tracks/1/clips/0/composition")),
        ]
    );
}

#[test]
fn a_composition_can_play_another_and_pass_its_params_on() {
    let timeline = check_with(
            r#"{"line": {"params": {"words": "?"}, "tracks": [{"id": "l", "kind": "video", "clips": [
                    {"id": "t", "text": {"content": "<${words}>"}, "start": 0, "duration": 2}]}]},
                "card": {"params": {"title": "Title"}, "tracks": [{"id": "k", "kind": "video", "clips": [
                    {"id": "top", "composition": "line", "params": {"words": "${title}!"}, "start": 1, "duration": 2}]}]}}"#,
            r#"[{"id": "v", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "params": {"title": "Hola"}, "start": 0, "duration": 3}]}]"#,
        )
        .unwrap();
    let clips = timeline.all_clips();
    let ids: Vec<&str> = clips.iter().map(|(_, clip)| clip.id.as_str()).collect();
    assert_eq!(ids, ["c", "top", "t"]);
    let Source::Text { text, .. } = &clips[2].1.source else {
        panic!("not text");
    };
    assert_eq!(text.content, "<Hola!>");
    let mut edges = timeline.edges(true);
    edges.sort_unstable();
    edges.dedup();
    assert_eq!(edges, [0, 30, 90]);
}

#[test]
fn resolves_clips_to_frames() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c2", "asset": "a", "start": 2.5, "in": 4, "duration": 3},
                    {"id": "c1", "asset": "a", "start": 0, "in": 1, "duration": 2.5, "mute": true}]},
                {"id": "a1", "kind": "audio", "clips": [
                    {"id": "m", "asset": "music", "start": 0, "duration": 5.5, "gain_db": -6}]}]"#,
        )
        .unwrap();

    assert_eq!(timeline.frames, 165);
    let video = &timeline.tracks[0];
    assert_eq!(
        video
            .clips
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["c1", "c2"],
        "sorted by start"
    );
    assert_eq!(
        (video.clips[1].start_frame, video.clips[1].end_frame),
        (75, 165)
    );
    let shown = video.clips[1].media().unwrap();
    assert_eq!(shown.path, Path::new("/proj/a.mp4"));
    assert_eq!(shown.picture, Some((1280, 720)));
    assert!(!video.clips[0].plays_audio() && video.clips[1].plays_audio());
    assert_eq!(video.clip_at(74).unwrap().1.id, "c1");
    assert_eq!(video.clip_at(75).unwrap().1.id, "c2");
    assert!(video.clip_at(165).is_none());

    let music = &timeline.tracks[1].clips[0];
    assert!(!music.shows_picture());
    assert!((music.gain_at(0.0, timeline.fps) - 0.501).abs() < 0.001);
}

#[test]
fn reports_every_problem_with_its_location() {
    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "duration": 4},
                    {"id": "c2", "asset": "a", "start": 3, "duration": 2},
                    {"id": "c3", "asset": "a", "start": 6, "in": 8, "duration": 5},
                    {"id": "c4", "asset": "nope", "start": 20, "duration": 1},
                    {"id": "c5", "asset": "music", "start": 30, "duration": 1},
                    {"id": "c1", "asset": "gone", "start": 40, "duration": -1, "opacity": 2}]}]"#,
    ));
    assert_eq!(
        found,
        [
            ("source_overrun", "/tracks/0/clips/2/duration".to_string()),
            ("unknown_asset", "/tracks/0/clips/3/asset".to_string()),
            ("missing_stream", "/tracks/0/clips/4/asset".to_string()),
            ("duplicate_id", "/tracks/0/clips/5/id".to_string()),
            ("invalid_time", "/tracks/0/clips/5/duration".to_string()),
            ("invalid_value", "/tracks/0/clips/5/opacity".to_string()),
            ("asset_unreadable", "/assets/gone/path".to_string()),
            ("overlap", "/tracks/0/clips/1/start".to_string()),
        ]
    );
}

#[test]
fn lines_paths_and_masks_resolve_and_are_validated() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "line", "shape": {"kind": "line", "points": [[-0.5, 0], [0.5, 0]]}, "start": 0, "duration": 1},
                    {"id": "arrow", "shape": {"kind": "arrow", "points": [[0, 0], [0.5, 0.5], [1, 0]], "width": 0.02, "outline": 0.002}, "start": 1, "duration": 1},
                    {"id": "path", "shape": {"kind": "path", "size": [0.2, 0.2], "path": "M0 0h10v10z", "view": [0, 0, 24, 24], "fill_rule": "evenodd"}, "start": 2, "duration": 1},
                    {"id": "cut", "asset": "a", "start": 3, "duration": 1, "mask": {"kind": "ellipse", "size": [0.5, 1], "feather": 0.1}},
                    {"id": "hole", "shape": {"size": [1, 1]}, "start": 4, "duration": 1, "mask": {"kind": "path", "path": "M0 0h10v10z", "invert": true}},
                    {"id": "opening", "asset": "a", "start": 5, "duration": 1,
                     "mask": {"kind": "ellipse", "size": [{"t": 0, "v": [0.1, 0.1]}, {"t": 1, "v": [1, 1]}], "position": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [0.5, 0]}]}}]}]"#,
        )
        .unwrap();
    let clips = &timeline.tracks[0].clips;
    assert!(clips.iter().all(Clip::shows_picture));
    assert!(clips[3].mask.is_some() && clips[4].mask.as_ref().unwrap().invert);
    assert!(clips[3].is_steady() && !clips[5].is_steady());

    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "dot", "shape": {"kind": "line", "points": [[0, 0]]}, "start": 0, "duration": 1},
                    {"id": "far", "shape": {"kind": "arrow", "points": [[0, 0], [3, 0]], "width": 0, "size": [1, 1]}, "start": 1, "duration": 1},
                    {"id": "box", "shape": {"size": [1, 1], "points": [[0, 0], [1, 1]], "path": "M0 0h1v1z"}, "start": 2, "duration": 1},
                    {"id": "none", "shape": {"kind": "path", "size": [1, 1]}, "start": 3, "duration": 1},
                    {"id": "bad", "shape": {"kind": "path", "size": [1, 1], "path": "M0 0 L 5"}, "start": 4, "duration": 1},
                    {"id": "unsized", "shape": {"kind": "path", "path": "M0 0h1v1z"}, "start": 5, "duration": 1},
                    {"id": "masks", "asset": "a", "start": 6, "duration": 1,
                     "mask": {"size": [-0.5, 1], "position": [9, 0], "radius": -1, "feather": 2, "path": "M0 0h1v1z"}},
                    {"id": "empty", "asset": "a", "start": 7, "duration": 1, "mask": {"kind": "path"}},
                    {"id": "keys", "asset": "a", "start": 9, "duration": 1,
                     "mask": {"size": [{"t": 0, "v": [1, 1]}, {"t": 1, "v": [5, 5]}], "feather": []}},
                    {"id": "flat", "asset": "a", "start": 8, "duration": 1, "mask": {"kind": "path", "path": "M0 0h5"}}]}]"#,
    ));
    let at = |pointer: &str| ("invalid_value", format!("/tracks/0/clips/{pointer}"));
    assert_eq!(
        found,
        [
            at("0/shape/points"),
            at("1/shape/points"),
            at("1/shape/width"),
            at("1/shape/size"),
            at("2/shape/points"),
            at("2/shape/path"),
            at("3/shape/path"),
            at("4/shape/path"),
            at("5/shape/size"),
            at("6/mask/size"),
            at("6/mask/position"),
            at("6/mask/radius"),
            at("6/mask/feather"),
            at("6/mask/path"),
            at("7/mask/path"),
            at("8/mask/size"),
            ("invalid_animation", "/tracks/0/clips/8/mask/feather".into()),
            at("9/mask/path"),
        ]
    );
}

#[test]
fn gradients_polygons_and_stars_resolve_and_are_validated() {
    let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "two", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff512f", "#dd2476"]}}, "start": 0, "duration": 1},
                    {"id": "round", "shape": {"kind": "ellipse", "size": [0.2, 0.2],
                     "gradient": {"kind": "radial", "center": [0.3, 0.3], "radius": 0.8,
                                  "stops": ["#ffffff", {"color": "#000000", "opacity": 0}]}}, "start": 1, "duration": 1},
                    {"id": "turning", "shape": {"kind": "star", "size": [0.2, 0.2], "sides": 7, "inner": 0.3, "radius": 0.01,
                     "gradient": {"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 360}], "stops": ["#ff0000", "#00ff00", "#0000ff"]}}, "start": 2, "duration": 1},
                    {"id": "hex", "shape": {"kind": "polygon", "size": [0.2, 0.2]}, "start": 3, "duration": 1}]}]"##,
        )
        .unwrap();
    let clips = &timeline.tracks[0].clips;
    assert!(clips[0].is_steady() && clips[1].is_steady() && clips[3].is_steady());
    assert!(!clips[2].is_steady(), "a turning gradient moves");
    let Source::Shape(shape) = &clips[2].source else {
        panic!()
    };
    assert_eq!(
        shape.gradient.as_ref().unwrap().positions(0.0),
        [0.0, 0.5, 1.0]
    );

    let found = codes(check(
        r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "one", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff0000"]}}, "start": 0, "duration": 1},
                    {"id": "order", "shape": {"size": [1, 1], "gradient": {"stops": [{"at": 0.6, "color": "#ff0000"}, {"at": 0.4, "color": "#00ff00"}]}}, "start": 1, "duration": 1},
                    {"id": "outside", "shape": {"size": [1, 1], "gradient": {"stops": ["#ff0000", {"at": 1.5, "color": "#00ff00", "opacity": 2}]}}, "start": 2, "duration": 1},
                    {"id": "both", "shape": {"size": [1, 1], "color": "#ff0000", "gradient": {"stops": ["#ff0000", "#00ff00"]}}, "start": 3, "duration": 1},
                    {"id": "mixed", "shape": {"size": [1, 1], "gradient": {"angle": 90, "center": [0, 0], "radius": 1, "stops": ["#ff0000", "#00ff00"]}}, "start": 4, "duration": 1},
                    {"id": "sides", "shape": {"kind": "polygon", "size": [1, 1], "sides": 2}, "start": 5, "duration": 1},
                    {"id": "inner", "shape": {"kind": "star", "size": [1, 1], "inner": 1.2, "sides": 101}, "start": 6, "duration": 1},
                    {"id": "misplaced", "shape": {"size": [1, 1], "sides": 5, "inner": 0.5}, "start": 7, "duration": 1},
                    {"id": "keys", "shape": {"size": [1, 1], "gradient": {"angle": [], "stops": ["#ff0000", {"color": []}]}}, "start": 8, "duration": 1}]}]"##,
    ));
    let at = |code: &'static str, pointer: &str| (code, format!("/tracks/0/clips/{pointer}"));
    assert_eq!(
        found,
        [
            at("invalid_gradient", "0/shape/gradient/stops"),
            at("invalid_gradient", "1/shape/gradient/stops/1/at"),
            at("invalid_gradient", "2/shape/gradient/stops/1/at"),
            at("invalid_value", "2/shape/gradient/stops/1/opacity"),
            at("color_and_gradient", "3/shape/gradient"),
            at("invalid_value", "4/shape/gradient/center"),
            at("invalid_value", "4/shape/gradient/radius"),
            at("invalid_value", "5/shape/sides"),
            at("invalid_value", "6/shape/sides"),
            at("invalid_value", "6/shape/inner"),
            at("invalid_value", "7/shape/sides"),
            at("invalid_value", "7/shape/inner"),
            at("invalid_animation", "8/shape/gradient/stops/1/color"),
            at("invalid_animation", "8/shape/gradient/angle"),
        ]
    );

    // The background takes a gradient, which can move like any other.
    let background = |gradient: &str| {
        let json = format!(
            r##"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30, "background": {gradient}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "shape": {{"size": [0.5, 0.5]}}, "start": 0, "duration": 1}}]}}]}}"##
        );
        let project: Project = serde_json::from_str(&json).unwrap();
        resolve(&project, Path::new("/proj"), &mut |_| unreachable!())
    };
    let timeline = background(r##"{"angle": 45, "stops": ["#000000", "#ffffff"]}"##).unwrap();
    assert!(timeline.background_gradient.is_some());
    assert_eq!(
        background(r##""#102030""##).unwrap().background,
        [0x10, 0x20, 0x30]
    );
    let moving = background(
        r##"{"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 90}], "stops": ["#000000", {"at": [{"t": 0, "v": 0.2}, {"t": 1, "v": 1}], "color": "#ffffff"}]}"##,
    )
    .unwrap();
    let gradient = moving.background_gradient.unwrap();
    assert!(!gradient.is_fixed());
    assert!((gradient.positions(0.5)[1] - 0.6).abs() < 1e-9);
    assert_eq!(
        codes(background(
            r##"{"kind": "radial", "center": [{"t": 1, "v": [0, 0]}, {"t": 0, "v": [1, 1]}], "radius": [{"t": 0, "v": 0.5}, {"t": 1, "v": 0}],
                 "stops": ["#000000", {"at": [{"t": 0, "v": 0.5}, {"t": 1, "v": 1.5}], "color": "#ffffff"}]}"##
        )),
        [
            (
                "invalid_gradient",
                "/output/background/stops/1/at".to_string()
            ),
            ("invalid_animation", "/output/background/center".to_string()),
            ("invalid_value", "/output/background/radius".to_string()),
        ]
    );
    // A stop that moves behind the one ahead of it is held at its place,
    // as in CSS; one that does not move must be in order.
    let crossing = background(
        r##"{"stops": ["#000000", {"at": 0.5, "color": "#ff0000"}, {"at": [{"t": 0, "v": 0.8}, {"t": 1, "v": 0.2}], "color": "#ffffff"}, "#00ff00"]}"##,
    )
    .unwrap();
    let gradient = crossing.background_gradient.unwrap();
    assert_eq!(gradient.positions(0.0), [0.0, 0.5, 0.8, 1.0]);
    assert_eq!(gradient.positions(1.0), [0.0, 0.5, 0.5, 1.0]);
}

#[test]
fn text_fades_and_animation_resolve_and_are_validated() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "title", "text": {"content": "Hello"}, "start": 0, "duration": 2, "fade_in": 0.5, "fade_out": 1,
                     "opacity": [{"t": 0, "v": 0.5, "ease": "hold"}, {"t": 2, "v": 1}],
                     "position": [{"t": 0, "v": [0, 0]}, {"t": 1, "v": [1, 0.5]}]}]}]"#,
        )
        .unwrap();
    let title = &timeline.tracks[0].clips[0];
    assert!(title.shows_picture() && !title.plays_audio() && !title.is_steady());
    assert_eq!((title.fade_in, title.fade_out), (15, 30));
    assert_eq!(title.position.at(0.5), Some([0.5, 0.25]));
    // Mid-clip no fade is active and the held opacity key applies.
    assert_eq!(title.opacity_at(20, timeline.fps), 0.5);
    // The first frame of the fade-in is sampled at its middle.
    assert!((title.opacity_at(0, timeline.fps) - 0.5 * 0.5 / 15.0).abs() < 1e-9);
    assert_eq!(title.fade(59.5), 0.5 / 30.0);

    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "both", "asset": "a", "text": {"content": "x"}, "start": 0, "duration": 1},
                    {"id": "keys", "asset": "a", "start": 1, "duration": 1, "opacity": [{"t": 1, "v": 1}, {"t": 0, "v": 2}], "scale": []},
                    {"id": "fades", "asset": "a", "start": 2, "duration": 1, "fade_in": 0.8, "fade_out": 0.8},
                    {"id": "blank", "text": {"content": " ", "size": 0}, "start": 3, "duration": 1}]},
                {"id": "m", "kind": "audio", "clips": [{"id": "words", "text": {"content": "x"}, "start": 0, "duration": 1}]}]"#,
    ));
    assert_eq!(
        found,
        [
            ("invalid_clip", "/tracks/0/clips/0".to_string()),
            ("invalid_animation", "/tracks/0/clips/1/opacity".to_string()),
            ("invalid_animation", "/tracks/0/clips/1/scale".to_string()),
            ("invalid_time", "/tracks/0/clips/2/fade_out".to_string()),
            (
                "invalid_value",
                "/tracks/0/clips/3/text/content".to_string()
            ),
            ("invalid_value", "/tracks/0/clips/3/text/size".to_string()),
            ("missing_stream", "/tracks/1/clips/0/text".to_string()),
        ]
    );
}

#[test]
fn rotation_shadow_and_outline_are_validated() {
    let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "tilted", "asset": "a", "start": 0, "duration": 1, "rotation": -8,
                     "shadow": {"color": "#102030", "blur": 0}},
                    {"id": "spin", "shape": {"size": [0.2, 0.2], "outline": 0.01}, "start": 1, "duration": 1,
                     "rotation": [{"t": 0, "v": 0}, {"t": 1, "v": 360}]}]}]"##,
        )
        .unwrap();
    let (tilted, spin) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
    assert_eq!(tilted.rotation, Animated::Fixed(-8.0));
    let shadow = tilted.shadow.as_ref().unwrap();
    assert_eq!(
        (shadow.opacity, shadow.offset, shadow.blur),
        (0.5, [0.0, 0.01], 0.0),
        "defaults fill in what is left out"
    );
    assert!(tilted.is_steady() && !spin.is_steady());
    assert_eq!(spin.rotation.at(0.5), Some(180.0));

    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "keys", "asset": "a", "start": 0, "duration": 1, "rotation": [{"t": 1, "v": 0}, {"t": 0, "v": 9}]},
                    {"id": "dark", "asset": "a", "start": 1, "duration": 1, "shadow": {"opacity": 2, "offset": [0, 3], "blur": -1}},
                    {"id": "line", "shape": {"size": [0.5, 0.5], "outline": 1.5}, "start": 2, "duration": 1}]}]"#,
    ));
    assert_eq!(
        found,
        [
            (
                "invalid_animation",
                "/tracks/0/clips/0/rotation".to_string()
            ),
            (
                "invalid_value",
                "/tracks/0/clips/1/shadow/opacity".to_string()
            ),
            (
                "invalid_value",
                "/tracks/0/clips/1/shadow/offset".to_string()
            ),
            ("invalid_value", "/tracks/0/clips/1/shadow/blur".to_string()),
            (
                "invalid_value",
                "/tracks/0/clips/2/shape/outline".to_string()
            ),
        ]
    );
    assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "shadow": {"spread": 1}}]}]}"#
            )
            .is_err(),
            "unknown shadow fields are rejected"
        );
}

#[test]
fn new_effects_resolve_and_are_validated() {
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "all", "asset": "a", "start": 0, "duration": 1,
                 "effects": {"lens": 0.3, "rgb_split": {}, "glow": {"radius": 0.05},
                             "directional_blur": {"angle": 90}, "zoom_blur": {"center": [0.5, -0.5]},
                             "spin_blur": {"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 20}]}}},
                {"id": "off", "asset": "a", "start": 1, "duration": 1,
                 "effects": {"glow": {"amount": 0}, "zoom_blur": {"amount": 0}}}]}]"#,
    )
    .unwrap();
    let (all, off) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
    let effects = &all.effects;
    let glow = effects.glow.as_ref().unwrap();
    assert_eq!(
        (&glow.amount, &glow.radius, &glow.threshold),
        (
            &Animated::Fixed(0.6),
            &Animated::Fixed(0.05),
            &Animated::Fixed(0.6)
        ),
        "an effect's own defaults fill in"
    );
    assert_eq!(
        effects.rgb_split.as_ref().unwrap().amount,
        Animated::Fixed(0.005)
    );
    assert!(!effects.is_neutral() && effects.softens() && !all.is_steady());
    assert!(off.effects.is_neutral(), "a strength of 0 is off");
    let names: Vec<&str> = effects.active().iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "lens",
            "rgb_split",
            "glow",
            "directional_blur",
            "zoom_blur",
            "spin_blur"
        ],
        "in the order they apply"
    );

    let issues = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "c", "asset": "a", "start": 0, "duration": 1,
                 "effects": {"lens": 1.5, "rgb_split": {"amount": 0.2, "angle": 1000},
                             "glow": {"amount": 5, "radius": -0.1, "threshold": 2},
                             "directional_blur": {"amount": 0.6},
                             "zoom_blur": {"amount": 1.2, "center": [2, 0]},
                             "spin_blur": {"angle": [{"t": 0, "v": 0}, {"t": 1, "v": 100}],
                                           "center": [{"t": 1, "v": [0, 0]}, {"t": 0, "v": [0, 0]}]}}}]}]"#,
    )
    .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    let at = |field: &str| format!("/tracks/0/clips/0/effects/{field}");
    let want: Vec<(&str, String)> = [
        ("invalid_value", "lens"),
        ("invalid_value", "rgb_split/amount"),
        ("invalid_value", "glow/amount"),
        ("invalid_value", "glow/radius"),
        ("invalid_value", "glow/threshold"),
        ("invalid_value", "directional_blur/amount"),
        ("invalid_value", "zoom_blur/amount"),
        ("invalid_value", "spin_blur/angle"),
        ("invalid_value", "zoom_blur/center"),
        ("invalid_animation", "spin_blur/center"),
    ]
    .into_iter()
    .map(|(code, field)| (code, at(field)))
    .collect();
    let want: Vec<(&str, &str)> = want.iter().map(|(c, p)| (*c, p.as_str())).collect();
    assert_eq!(found, want, "any angle of direction is fine");
    assert_eq!(
        issues[0].message,
        "clip c: effects lens must be between -1 and 1"
    );
    assert_eq!(
        issues[0].hint.as_deref(),
        Some("0.3 is a fisheye punch, -0.3 a pinch")
    );
    assert!(issues[8].hint.is_some(), "{:?}", issues[8]);
    assert!(
        serde_json::from_str::<Project>(
            r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1,
                     "effects": {"glow": {"size": 1}}}]}]}"#
        )
        .is_err(),
        "unknown effect fields are rejected"
    );
}

#[test]
fn new_effects_keep_old_keys_and_leave_out_their_defaults() {
    let effects: crate::project::Effects = serde_json::from_str(r#"{"vignette": 0.5}"#).unwrap();
    assert_eq!(
        format!("{effects:?}"),
        "Effects { sharpen: Fixed(0.0), vignette: Fixed(0.5), blur: Fixed(0.0) }",
        "piece keys made before the new effects stay valid"
    );
    let written = r#"{"lens":-0.2,"rgb_split":{},"glow":{"threshold":0.8},"blur":0.01,"zoom_blur":{"center":[0.0,0.5]},"spin_blur":{"angle":4.0}}"#;
    let effects: crate::project::Effects = serde_json::from_str(written).unwrap();
    assert_eq!(serde_json::to_string(&effects).unwrap(), written);
    assert!(format!("{effects:?}").contains("zoom_blur: ZoomBlur"));
}

#[test]
fn grade_and_effects_resolve_and_are_validated() {
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "graded", "asset": "a", "start": 0, "duration": 1,
                     "grade": {"saturation": 0, "temperature": 0.3}, "effects": {"blur": 0.02}},
                    {"id": "fading", "shape": {"size": [1, 1]}, "start": 1, "duration": 1,
                     "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 1, "v": 0}]}}]}]"#,
    )
    .unwrap();
    let (graded, fading) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
    assert_eq!(graded.grade.saturation, Animated::Fixed(0.0));
    assert_eq!(
        graded.grade.contrast,
        Animated::Fixed(1.0),
        "defaults fill in"
    );
    assert!(!graded.grade.is_neutral() && !graded.effects.is_neutral());
    assert!(graded.is_steady() && !fading.is_steady());
    assert_eq!(fading.grade.saturation.at(0.25), Some(0.75));

    let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "asset": "a", "start": 0, "duration": 1,
                     "grade": {"gamma": 0, "saturation": 5, "hue": 400},
                     "effects": {"vignette": -1, "blur": [{"t": 1, "v": 0}, {"t": 0, "v": 0.1}]}}]}]"#,
        )
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/0/grade/gamma"),
            ("invalid_value", "/tracks/0/clips/0/grade/saturation"),
            ("invalid_value", "/tracks/0/clips/0/effects/vignette"),
            ("invalid_animation", "/tracks/0/clips/0/effects/blur"),
        ],
        "any number of degrees turns the hue"
    );
    assert_eq!(
        issues[1].message,
        "clip c: grade saturation must be between 0 and 4"
    );
    assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "grade": {"exposure": 1}}]}]}"#
            )
            .is_err(),
            "unknown grade fields are rejected"
        );
}

#[test]
fn luts_are_read_at_resolve_and_curves_are_validated() {
    let dir = std::env::temp_dir().join(format!("dukcut-core-lut-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("good.cube");
    std::fs::write(&good, "LUT_1D_SIZE 2\n1 1 1\n0 0 0\n").unwrap();
    let bad = dir.join("bad.cube");
    std::fs::write(&bad, "LUT_3D_SIZE 2\n0 0 0\n").unwrap();
    let clip = |id: &str, start: u32, grade: &str| {
        format!(
            r#"{{"id": "{id}", "shape": {{"size": [1, 1]}}, "start": {start}, "duration": 1, "grade": {grade}}}"#
        )
    };
    let tracks = |clips: &[String]| {
        format!(
            r#"[{{"id": "v", "kind": "video", "clips": [{}]}}]"#,
            clips.join(",")
        )
    };
    let timeline = check(&tracks(&[
            clip("a", 0, &format!(r#"{{"lut": {{"path": {:?}, "intensity": [{{"t": 0, "v": 0}}, {{"t": 1, "v": 1}}]}}}}"#, good)),
            clip("b", 1, &format!(r#"{{"lut": {{"path": {:?}, "intensity": 0}}, "curves": {{"master": [[0, 0], [1, 1]]}}}}"#, good)),
            clip("c", 2, r#"{"curves": {"r": [[0, 0.1], [0.5, 0.7], [1, 1]]}}"#),
        ]))
        .unwrap();
    let clips = &timeline.tracks[0].clips;
    let cube = clips[0].lut.as_ref().unwrap();
    assert!(!cube.three_d && cube.size == 2);
    assert!(
        Arc::ptr_eq(cube, clips[1].lut.as_ref().unwrap()),
        "read once"
    );
    assert!(!clips[0].grade.is_neutral() && !clips[0].grade.is_fixed());
    assert!(!clips[0].is_steady());
    assert!(
        clips[1].grade.is_neutral(),
        "intensity 0 and identity curves"
    );
    assert!(!clips[2].grade.is_neutral() && clips[2].is_steady());

    let issues = check(&tracks(&[
            clip("a", 0, r#"{"lut": {"path": "missing.cube"}}"#),
            clip("b", 1, &format!(r#"{{"lut": {{"path": {:?}, "intensity": 2}}}}"#, bad)),
            clip("c", 2, r#"{"curves": {"master": [[0, 0]], "r": [[0.5, 0], [0.2, 1]], "g": [[0, 0], [1, 1.5]]}}"#),
        ]))
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("lut_unreadable", "/tracks/0/clips/0/grade/lut/path"),
            ("invalid_value", "/tracks/0/clips/1/grade/lut/intensity"),
            ("invalid_lut", "/tracks/0/clips/1/grade/lut/path"),
            ("invalid_value", "/tracks/0/clips/2/grade/curves/master"),
            ("invalid_value", "/tracks/0/clips/2/grade/curves/r"),
            ("invalid_value", "/tracks/0/clips/2/grade/curves/g"),
        ]
    );
    // Range checks read like every other grade value's; the rest say how to fix them.
    assert!(
        issues[1]
            .message
            .contains("grade lut intensity must be between 0 and 1")
    );
    assert!(
        issues
            .iter()
            .enumerate()
            .all(|(n, issue)| n == 1 || issue.hint.is_some())
    );
    assert!(
        issues[2].message.contains("has 1 entries"),
        "{}",
        issues[2].message
    );

    // Curves move through keyframes of whole curves with as many points.
    let timeline = check(&tracks(&[clip(
        "a",
        0,
        r#"{"curves": {"master": [{"t": 0, "v": [[0, 0], [0.5, 0.5], [1, 1]]}, {"t": 1, "v": [[0, 0], [0.5, 0.7], [1, 1]]}]}}"#,
    )]))
    .unwrap();
    let grade = &timeline.tracks[0].clips[0].grade;
    assert!(!grade.is_fixed() && !grade.is_neutral());
    assert!(!timeline.tracks[0].clips[0].is_steady());
    assert_eq!(
        grade.curves.master.at(0.5).unwrap(),
        [[0.0, 0.0], [0.5, 0.6], [1.0, 1.0]]
    );
    let issues = check(&tracks(&[
            clip("a", 0, r#"{"curves": {"master": [{"t": 0, "v": [[0, 0], [1, 1]]}, {"t": 1, "v": [[0, 0], [0.5, 0.7], [1, 1]]}]}}"#),
            clip("b", 1, r#"{"curves": {"r": [{"t": 1, "v": [[0, 0], [1, 1]]}, {"t": 0, "v": [[0, 0], [1, 1]]}]}}"#),
            clip("c", 2, r#"{"curves": {"g": [{"t": 0, "v": [[0, 0], [1, 0.9]], "ease": "out_back"}, {"t": 1, "v": [[0, 0], [1, 1]]}]}}"#),
        ]))
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/0/grade/curves/master"),
            ("invalid_animation", "/tracks/0/clips/1/grade/curves/r"),
            ("invalid_value", "/tracks/0/clips/2/grade/curves/g"),
        ]
    );
    assert!(
        issues[0].message.contains("2, 3 points"),
        "{}",
        issues[0].message
    );
    assert!(issues[0].hint.as_ref().unwrap().contains("same points"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn blends_keys_and_adjustments_resolve_and_are_validated() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "shot", "asset": "a", "start": 0, "duration": 2,
                     "chroma_key": {"tolerance": [{"t": 0, "v": 0.1}, {"t": 2, "v": 0.3}]}}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "glow", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "blend": "screen"},
                    {"id": "look", "adjustment": {}, "start": 1, "duration": 1, "grade": {"contrast": 1.2},
                     "mask": {"kind": "ellipse"}, "opacity": 0.5,
                     "transition": {"kind": "dissolve", "duration": 0.5}}]}]"#,
        )
        .unwrap();
    let (shot, glow, look) = (
        &timeline.tracks[0].clips[0],
        &timeline.tracks[1].clips[0],
        &timeline.tracks[1].clips[1],
    );
    let key = shot.chroma_key.as_ref().unwrap();
    assert_eq!(
        key.color,
        project::Color([0x00, 0xb1, 0x40]),
        "defaults fill in"
    );
    assert_eq!(key.spill, Animated::Fixed(0.5));
    assert!(!shot.is_steady(), "an animated key changes the picture");
    assert_eq!(glow.blend, BlendMode::Screen);
    assert!(glow.uses_backdrop() && !shot.uses_backdrop());
    assert!(look.is_adjustment() && look.uses_backdrop());
    assert!(!look.shows_picture() && look.changes_picture() && !look.plays_audio());
    assert_eq!(look.spare(timeline.fps), (None, None), "it never runs out");
    // It counts where the picture changes, though it shows none.
    assert!(timeline.edges(true).contains(&60));

    let issues = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "duration": 1,
                     "chroma_key": {"color": "#808080", "softness": 2, "spill": [{"t": 1, "v": 0}, {"t": 0, "v": 1}]}},
                    {"id": "b", "text": {"content": "Hi"}, "start": 1, "duration": 1, "chroma_key": {}},
                    {"id": "c", "adjustment": {}, "asset": "a", "start": 2, "duration": 1},
                    {"id": "d", "adjustment": {}, "start": 3, "duration": 1, "scale": 0.5, "crop": [0, 0, 0.5, 0.5],
                     "blend": "multiply", "shadow": {}},
                    {"id": "e", "shape": {"size": [1, 1]}, "start": 4, "duration": 1},
                    {"id": "f", "adjustment": {}, "start": 5, "duration": 1,
                     "transition": {"kind": "slide", "duration": 0.5}}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "g", "adjustment": {}, "start": 0, "duration": 1},
                    {"id": "h", "asset": "music", "start": 1, "duration": 1, "blend": "screen", "chroma_key": {}}]}]"##,
        )
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/0/chroma_key/softness"),
            ("invalid_animation", "/tracks/0/clips/0/chroma_key/spill"),
            ("invalid_value", "/tracks/0/clips/0/chroma_key/color"),
            ("invalid_value", "/tracks/0/clips/1/chroma_key"),
            ("invalid_clip", "/tracks/0/clips/2"),
            ("invalid_value", "/tracks/0/clips/3/crop"),
            ("invalid_value", "/tracks/0/clips/3/shadow"),
            ("invalid_value", "/tracks/0/clips/3/blend"),
            ("missing_stream", "/tracks/1/clips/0/adjustment"),
        ],
        "like other picture settings, blend and chroma_key are ignored on an audio track"
    );
    assert!(issues.iter().skip(2).all(|issue| issue.hint.is_some()));
    assert_eq!(
        issues[3].message,
        "clip b: chroma_key applies only to clips that play an asset or a composition"
    );
    // Scale, position and rotation move what is beneath it, animated
    // like on any clip, and are held to the same ranges.
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "e", "shape": {"size": [1, 1]}, "start": 0, "duration": 2}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "zoom", "adjustment": {}, "start": 0, "duration": 2,
                     "scale": [{"t": 0, "v": 1, "ease": "out_back"}, {"t": 1, "v": 1.5}],
                     "position": [0.1, -0.2], "rotation": [{"t": 0, "v": 0}, {"t": 2, "v": 90}]}]}]"#,
    )
    .unwrap();
    let zoom = &timeline.tracks[1].clips[0];
    assert!(zoom.is_adjustment() && !zoom.is_steady());
    assert_eq!(zoom.position, Animated::Fixed([0.1, -0.2]));
    let issues = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "zoom", "adjustment": {}, "start": 0, "duration": 1, "scale": 0}]}]"#,
    )
    .unwrap_err();
    assert_eq!(
        (issues[0].code, issues[0].path.as_str()),
        ("invalid_value", "/tracks/0/clips/0/scale")
    );
    // Once the rest is fixed, the slide is what is wrong.
    let issues = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "e", "shape": {"size": [1, 1]}, "start": 0, "duration": 1},
                    {"id": "f", "adjustment": {}, "start": 1, "duration": 1,
                     "transition": {"kind": "slide", "duration": 0.5}}]}]"#,
    )
    .unwrap_err();
    assert_eq!(
        (issues[0].code, issues[0].path.as_str()),
        ("invalid_value", "/tracks/0/clips/1/transition/kind")
    );
    assert!(
            serde_json::from_str::<Project>(
                r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
                    "tracks": [{"id": "v", "kind": "video", "clips": [
                        {"id": "c", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "blend": "burn"}]}]}"#
            )
            .is_err(),
            "unknown blend modes are rejected"
        );
}

#[test]
fn transcripts_are_read_at_resolve_for_every_asset_that_names_one() {
    let dir = std::env::temp_dir().join(format!("dukcut-core-transcript-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
            dir.join("good.json"),
            r#"{"version": 1, "segments": [{"start": 0, "end": 1, "text": "Hi", "words": [{"text": "Hi", "start": 0.1, "end": 0.4}]}]}"#,
        )
        .unwrap();
    std::fs::write(
        dir.join("bad.json"),
        r#"{"version": 1, "segments": [{"start": 2, "end": 1, "text": ""}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("other.json"), r#"{"text": "hello"}"#).unwrap();
    let project = |assets: &str| {
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30}},
                    "assets": {{{assets}}},
                    "tracks": [{{"id": "v", "kind": "video", "clips": [
                        {{"id": "c", "asset": "a", "start": 0, "duration": 1}}]}}]}}"#
        );
        let project: Project = serde_json::from_str(&json).unwrap();
        resolve(&project, &dir, &mut |_| Ok(media(10.0, true, true)))
    };
    let timeline = project(r#""a": {"path": "a.mp4", "transcript": "good.json"}"#).unwrap();
    let transcript = timeline.tracks[0].clips[0]
        .media()
        .unwrap()
        .transcript
        .as_ref()
        .unwrap();
    assert_eq!(transcript.words().next().unwrap().text, "Hi");

    let issues = project(
            r#""a": {"path": "a.mp4"}, "gone": {"path": "x.mp4", "transcript": "missing.json"},
               "bad": {"path": "x.mp4", "transcript": "bad.json"}, "other": {"path": "x.mp4", "transcript": "other.json"},
               "empty": {"path": "x.mp4", "transcript": " "}"#,
        )
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_transcript", "/assets/bad/transcript"),
            ("transcript_unreadable", "/assets/empty/transcript"),
            ("transcript_unreadable", "/assets/gone/transcript"),
            ("invalid_transcript", "/assets/other/transcript"),
        ]
    );
    assert!(
        issues[0]
            .message
            .contains("segments/0: ends at 1 before it starts at 2")
    );
    assert!(issues[3].hint.as_deref().unwrap().contains("--import"));
}

#[test]
fn hints_say_how_to_fix_an_overrun() {
    let issues = check(r#"[{"id": "v1", "kind": "video", "clips": [{"id": "c1", "asset": "a", "start": 0, "in": 8, "duration": 5}]}]"#)
            .unwrap_err();
    assert_eq!(
        issues[0].message,
        "clip c1 reads asset a up to 13.000s but it lasts 10.000s"
    );
    assert_eq!(
        issues[0].hint.as_deref(),
        Some("set duration to at most 2.000")
    );
}

#[test]
fn speed_scales_the_source_a_clip_reads() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "fast", "asset": "a", "start": 0, "in": 1, "duration": 4, "speed": 2},
                    {"id": "slow", "asset": "a", "start": 4, "in": 1, "duration": 2, "speed": 0.5, "pitch": "shift"},
                    {"id": "odd", "asset": "a", "start": 6, "in": 0, "duration": 2, "speed": 1.5},
                    {"id": "hold", "asset": "a", "start": 8, "in": 9.5, "duration": 30, "speed": 0}]}]"#,
        )
        .unwrap();
    let fps = timeline.fps;
    let [fast, slow, odd, hold] = &timeline.tracks[0].clips[..] else {
        panic!()
    };
    // Output frame n shows source time in + n / fps × speed.
    assert_eq!(fast.source_time(0, fps), Time::from_secs_f64(1.0));
    assert_eq!(fast.source_time(15, fps), Time::from_secs_f64(2.0));
    assert_eq!(slow.source_time(120 + 3, fps), Time::from_secs_f64(1.05));
    assert_eq!(slow.pitch, Pitch::Shift);
    assert_eq!(
        odd.source_time(180 + 3, fps),
        fps.frame_time(4) + Time(fps.frame_time(1).0 / 2)
    );
    assert_eq!(hold.source_time(500, fps), Time::from_secs_f64(9.5));
    assert!(
        fast.plays_audio() && !hold.plays_audio(),
        "a freeze frame is silent"
    );
    assert!(hold.is_frozen() && fast.is_sped() && !fast.is_frozen());

    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "over", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": 2},
                    {"id": "neg", "asset": "a", "start": 5, "duration": 1, "speed": -0.05},
                    {"id": "tiny", "asset": "a", "start": 6, "duration": 1, "speed": 0.05},
                    {"id": "words", "text": {"content": "x"}, "start": 7, "duration": 1, "speed": 2},
                    {"id": "ok", "asset": "a", "start": 8, "in": 2, "duration": 4, "speed": 2}]}]"#,
    ));
    assert_eq!(
        found,
        [
            ("source_overrun", "/tracks/0/clips/0/duration".to_string()),
            ("invalid_value", "/tracks/0/clips/1/speed".to_string()),
            ("invalid_value", "/tracks/0/clips/2/speed".to_string()),
            ("invalid_value", "/tracks/0/clips/3/speed".to_string()),
        ]
    );
    let issues = check(r#"[{"id": "v1", "kind": "video", "clips": [{"id": "c1", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": 2}]}]"#)
            .unwrap_err();
    assert_eq!(
        issues[0].message,
        "clip c1 reads asset a up to 12.000s at speed 2 but it lasts 10.000s"
    );
    assert_eq!(
        issues[0].hint.as_deref(),
        Some("set duration to at most 4.000, or speed to at most 1.600")
    );
}

#[test]
fn a_reversed_clip_plays_the_same_stretch_of_source_from_its_end() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "back", "asset": "a", "start": 0, "in": 1, "duration": 2, "speed": -1},
                    {"id": "fast", "asset": "a", "start": 2, "in": 1, "duration": 2, "speed": -2},
                    {"id": "ramp", "asset": "a", "start": 4, "in": 1, "duration": 2,
                     "speed": [{"t": 0, "v": -1}, {"t": 2, "v": -3}]}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "ahead", "asset": "a", "start": 0, "in": 1, "duration": 2, "speed": 1},
                    {"id": "fast_ahead", "asset": "a", "start": 2, "in": 1, "duration": 2, "speed": 2}]}]"#,
        )
        .unwrap();
    let fps = timeline.fps;
    let [back, fast, ramp] = &timeline.tracks[0].clips[..] else {
        panic!()
    };
    let [ahead, fast_ahead] = &timeline.tracks[1].clips[..] else {
        panic!()
    };
    assert!(back.reversed() && fast.reversed() && ramp.reversed() && !ahead.reversed());
    // Flipping the sign shows the same frames in reverse order.
    for n in 0..60 {
        assert_eq!(back.source_time(n, fps), ahead.source_time(59 - n, fps));
        assert_eq!(
            fast.source_time(60 + n, fps),
            fast_ahead.source_time(60 + 59 - n, fps)
        );
    }
    // 1 to 3 s from 3 s down: the last frame shows the one at `in`.
    assert_eq!(back.source_time(0, fps), fps.frame_time(89));
    assert_eq!(back.source_time(59, fps), Time::from_secs_f64(1.0));
    assert_eq!(fast.source_time(60, fps), fps.frame_time(148));
    // The ramp plays 1 + 2 = 4 s of source in 2 s: 1 to 5 s, from the top.
    assert_eq!(
        ramp.source_span(Time::from_secs_f64(2.0)),
        Time::from_secs_f64(4.0)
    );
    assert_eq!(
        ramp.source_position(Time::ZERO, fps),
        Time::from_secs_f64(5.0)
    );
    // After 1 s it has played 1.5 s; frame n shows where it is at its end.
    assert_eq!(
        ramp.source_position(Time::from_secs_f64(1.0), fps),
        Time::from_secs_f64(3.5)
    );
    assert_eq!(ramp.source_time(120 + 29, fps), Time::from_secs_f64(3.5));
    assert_eq!(ramp.source_time(120 + 59, fps), Time::from_secs_f64(1.0));
    // Before its start it plays on above its stretch, after its end
    // below `in`: 5 s above and 1 s below at speed 2, 2.5 s and 0.5 s.
    assert_eq!(back.source_time(-1, fps), fps.frame_time(90));
    assert_eq!(fast.spare(fps), (Some(2.5), Some(0.5)));
    assert_eq!(back.spare(fps), (Some(7.0), Some(1.0)));
    assert_eq!(ahead.spare(fps), (Some(1.0), Some(7.0)));
    // The ramp starts at 1× and ends at 3×.
    let (start, end) = ramp.spare(fps);
    assert!((start.unwrap() - 5.0).abs() < 1e-6 && (end.unwrap() - 1.0 / 3.0).abs() < 1e-6);

    // `describe` names the stretch, the way it plays it and its handles.
    let text = crate::describe::clip(&timeline, "fast").unwrap();
    assert!(
        text.contains(
            "source    a 1.000-5.000 of 10.000s, played backwards from 5.000 to 1.000\n\
                 handles   5.000s after it at the clip's start, 1.000s before it at its end; \
                 at speed -2 that is 2.500s and 0.500s of timeline\n"
        ),
        "{text}"
    );
    let overview = crate::describe::overview(&timeline, None);
    assert!(
        overview.contains("back  0.000-2.000  a 3.000-1.000 reversed speed -1"),
        "{overview}"
    );

    // Backwards, too, it cannot read past the asset's end.
    let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c1", "asset": "a", "start": 0, "in": 2, "duration": 5, "speed": -2}]}]"#,
        )
        .unwrap_err();
    assert_eq!(issues[0].code, "source_overrun");
    assert_eq!(
        issues[0].message,
        "clip c1 plays asset a backwards from 12.000s at speed -2 but it lasts 10.000s"
    );
    assert_eq!(
        issues[0].hint.as_deref(),
        Some("set duration to at most 4.000, or speed to at least -1.600")
    );
    // Speeds between -0.1 and 0.1, and ramps that change direction.
    let found = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "slow", "asset": "a", "start": 0, "duration": 1, "speed": -0.05},
                    {"id": "turn", "asset": "a", "start": 1, "duration": 1,
                     "speed": [{"t": 0, "v": 1}, {"t": 1, "v": -1}]},
                    {"id": "ok", "asset": "a", "start": 2, "in": 5, "duration": 1,
                     "speed": [{"t": 0, "v": -0.1}, {"t": 1, "v": -10}]}]}]"#,
    )
    .unwrap_err();
    let found: Vec<_> = found
        .iter()
        .map(|issue| (issue.path.as_str(), issue.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "/tracks/0/clips/0/speed",
                "clip slow: speed is -0.05, must be 0 (a freeze frame), between 0.1 and 10, or between -10 and -0.1 (backwards)"
            ),
            (
                "/tracks/0/clips/1/speed",
                "clip turn: a speed ramp cannot change direction: its keyframes must all be between 0.1 and 10 or all between -10 and -0.1"
            )
        ]
    );
    // A composition still plays at its own pace, either way.
    let found = codes(check_with(
        r#"{"card": {"tracks": [{"id": "inner", "kind": "video", "clips": [
                    {"id": "x", "asset": "a", "start": 0, "duration": 2}]}]}}"#,
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "start": 0, "duration": 2, "speed": -1}]}]"#,
    ));
    assert_eq!(
        found,
        [("invalid_value", "/tracks/0/clips/0/speed".to_string())]
    );
}

#[test]
fn describe_lists_keys_and_their_eases() {
    let timeline = check(
            r##"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "card", "shape": {"size": [0.2, 0.2], "color": [{"t": 0, "v": "#ff0000", "ease": "hold"}, {"t": 1, "v": "#00ff00"}]},
                     "start": 0, "duration": 2,
                     "position": [{"t": 0, "v": [-1.2, 0], "ease": "out_back"}, {"t": 0.8, "v": [0, 0], "ease": [0.2, 0.8, 0.2, 1]}, {"t": 1.5, "v": [0.1, 0]}],
                     "scale": [{"t": 0, "v": 0.01, "ease": {"kind": "spring"}}, {"t": 0.6, "v": 1, "ease": {"kind": "steps", "count": 3}}],
                     "opacity": [{"t": 0, "v": 0}, {"t": 0.3, "v": 1}]}]}]"##,
        )
        .unwrap();
    let text = crate::describe::clip(&timeline, "card").unwrap();
    let keys: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("keys"))
        .collect();
    assert_eq!(
        keys,
        [
            "keys      scale 0s 0.01 spring(0.3), 0.6s 1",
            "keys      position 0s -1.2,0 out_back, 0.8s 0,0 bezier(0.2,0.8,0.2,1), 1.5s 0.1,0",
            "keys      opacity 0s 0, 0.3s 1",
            "keys      color 0s #ff0000 hold, 1s #00ff00",
        ],
        "{text}"
    );
}

#[test]
fn speed_ramps_take_only_eases_that_stay_between_their_keys() {
    let ramp = |ease: &str| {
        check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "r", "asset": "a", "start": 0, "duration": 2,
                     "speed": [{{"t": 0, "v": 0.2, "ease": {ease}}}, {{"t": 2, "v": 2}}]}}]}}]"#
        ))
    };
    for fine in [
        r#""out_bounce""#,
        r#""in_out_expo""#,
        "[0.2, 0.8, 0.2, 1]",
        r#"{"kind": "spring", "bounce": 0}"#,
        r#"{"kind": "steps", "count": 3}"#,
    ] {
        assert!(ramp(fine).is_ok(), "{fine}");
    }
    for overshooting in [
        r#""out_back""#,
        r#""in_elastic""#,
        "[0.3, -0.5, 0.7, 1]",
        r#"{"kind": "spring"}"#,
    ] {
        let issues = ramp(overshooting).unwrap_err();
        assert_eq!(issues.len(), 1, "{overshooting}");
        assert_eq!(issues[0].code, "invalid_value");
        assert_eq!(issues[0].path, "/tracks/0/clips/0/speed");
        assert!(
            issues[0]
                .message
                .contains("must stay between its keyframes")
        );
        assert!(issues[0].hint.as_deref().unwrap().contains("in_out_cubic"));
    }
    // Elsewhere they overshoot freely, and a bad ease says what is wrong.
    let found = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "s", "asset": "a", "start": 0, "duration": 2,
                     "opacity": [{"t": 0, "v": 0, "ease": "out_elastic"}, {"t": 1, "v": 1}],
                     "scale": [{"t": 0, "v": 0.1, "ease": [1.5, 0, 0.5, 1]}, {"t": 1, "v": 1}]}]}]"#,
        )
        .unwrap_err();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].code, "invalid_animation");
    assert_eq!(found[0].path, "/tracks/0/clips/0/scale");
    assert!(
        found[0].message.contains("x1 or x2 is outside 0 to 1"),
        "{}",
        found[0].message
    );
}

#[test]
fn a_frame_spans_the_source_up_to_the_next_one_whichever_way_the_clip_plays() {
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "plain", "asset": "a", "start": 0, "in": 1, "duration": 1, "frames": "blend"},
                    {"id": "slow", "asset": "a", "start": 1, "in": 1, "duration": 1, "speed": 0.25, "frames": "blend"},
                    {"id": "back", "asset": "a", "start": 2, "in": 1, "duration": 1, "speed": -2, "frames": "blend"},
                    {"id": "ramp", "asset": "a", "start": 3, "in": 1, "duration": 2, "frames": "blend",
                     "speed": [{"t": 0, "v": 1}, {"t": 2, "v": 3}]},
                    {"id": "hold", "asset": "a", "start": 5, "in": 1, "duration": 1, "speed": 0, "frames": "blend"},
                    {"id": "near", "asset": "a", "start": 6, "in": 1, "duration": 1}]}]"#,
        )
        .unwrap();
    let fps = timeline.fps;
    let [plain, slow, back, ramp, hold, near] = &timeline.tracks[0].clips[..] else {
        panic!()
    };
    let frame = fps.frame_time(1);
    // At speed 1 a frame spans one frame of source from what it shows.
    assert_eq!(
        plain.source_frame_span(3, fps),
        (plain.source_time(3, fps), plain.source_time(4, fps))
    );
    assert_eq!(
        plain.source_frame_span(3, fps).1 - plain.source_frame_span(3, fps).0,
        frame
    );
    // A quarter of one at 0.25.
    let (from, to) = slow.source_frame_span(60 + 5, fps);
    assert_eq!(from, slow.source_time(60 + 5, fps));
    assert_eq!(to - from, Time(frame.0 / 4));
    // Backwards, it starts at what the frame shows and reaches up to
    // what the frame before it shows: two frames of source at -2.
    let (from, to) = back.source_frame_span(120 + 7, fps);
    assert_eq!(from, back.source_time(120 + 7, fps));
    assert_eq!(to, back.source_time(120 + 6, fps));
    assert_eq!(to - from, Time(frame.0 * 2));
    // Along a ramp, the speeds added up over the frame: nearly 3 by
    // its last frame.
    let (from, to) = ramp.source_frame_span(180 + 59, fps);
    assert_eq!(
        (from, to),
        (ramp.source_time(239, fps), ramp.source_time(240, fps))
    );
    assert!(to - from > Time(frame.0 * 29 / 10) && to - from <= Time(frame.0 * 3));
    // A freeze frame spans nothing, and blends nothing.
    let (from, to) = hold.source_frame_span(300 + 9, fps);
    assert_eq!(from, to);
    assert!(!hold.blends_frames() && !near.blends_frames());
    assert!(plain.blends_frames() && slow.blends_frames() && back.blends_frames());
    assert_eq!(near.frames, Frames::Nearest);

    // Only clips that play an asset have source frames to blend.
    let found = codes(check_with(
        r#"{"card": {"tracks": [{"id": "inner", "kind": "video", "clips": [
                    {"id": "x", "asset": "a", "start": 0, "duration": 2}]}]}}"#,
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "start": 0, "duration": 2, "frames": "blend"},
                    {"id": "t", "text": {"content": "x"}, "start": 2, "duration": 1, "frames": "blend"},
                    {"id": "n", "asset": "a", "start": 3, "duration": 1, "frames": "nearest"}]},
                {"id": "fx", "kind": "video", "clips": [
                    {"id": "adj", "adjustment": {}, "start": 0, "duration": 1, "frames": "blend"}]}]"#,
    ));
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/0/frames".to_string()),
            ("invalid_value", "/tracks/0/clips/1/frames".to_string()),
            ("invalid_value", "/tracks/1/clips/0/frames".to_string()),
        ]
    );
    // `flow` is refused in the same places, the same way.
    let flowing = codes(check_with(
        r#"{"card": {"tracks": [{"id": "inner", "kind": "video", "clips": [
                    {"id": "x", "asset": "a", "start": 0, "duration": 2}]}]}}"#,
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "c", "composition": "card", "start": 0, "duration": 2, "frames": "flow"},
                    {"id": "t", "text": {"content": "x"}, "start": 2, "duration": 1, "frames": "flow"},
                    {"id": "n", "asset": "a", "start": 3, "duration": 1, "frames": "flow"}]},
                {"id": "fx", "kind": "video", "clips": [
                    {"id": "adj", "adjustment": {}, "start": 0, "duration": 1, "frames": "flow"}]}]"#,
    ));
    assert_eq!(flowing, found);
    let bad: Result<crate::Project, _> = crate::Project::parse(
        r#"{"version": 1, "output": {"width": 64, "height": 64, "fps": 30}, "assets": {},
                "tracks": [{"id": "v", "kind": "video", "clips": [
                    {"id": "c", "text": {"content": "x"}, "start": 0, "duration": 1, "frames": "smooth"}]}]}"#,
    );
    assert!(bad.is_err(), "an unknown way of making frames is rejected");

    // `describe` shows it.
    let overview = crate::describe::overview(&timeline, None);
    assert!(
        overview.contains("slow  1.000-2.000  a 1.000-1.250 speed 0.25 frames blend"),
        "{overview}"
    );
    let flowing = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "slow", "asset": "a", "start": 1, "in": 1, "duration": 1, "speed": 0.25, "frames": "flow"}]}]"#,
    )
    .unwrap();
    let clip = &flowing.tracks[0].clips[0];
    assert!(clip.blends_frames() && clip.frames == Frames::Flow);
    let overview = crate::describe::overview(&flowing, None);
    assert!(
        overview.contains("slow  1.000-2.000  a 1.000-1.250 speed 0.25 frames flow"),
        "{overview}"
    );
}

#[test]
fn a_transition_needs_source_on_the_side_a_reversed_clip_plays_into() {
    // 0.4 s is 12 frames: 6 each side of the cut.
    let messages = |b: &str, c: &str| -> Vec<String> {
        check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2}},
                    {{"id": "b", "asset": "a", "start": 2, "duration": 2, "speed": -1, {b},
                      "transition": {{"kind": "dissolve", "duration": 0.4}}}},
                    {{"id": "c", "asset": "a", "start": 4, "in": 5, "duration": 1, {c}
                      "transition": {{"kind": "dissolve", "duration": 0.4}}}}]}}]"#
        ))
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|issue| issue.message)
        .collect()
    };
    // 3 to 5 s backwards: 5 s above it and 3 s below.
    assert!(messages(r#""in": 3"#, "").is_empty());
    // Ending at 10 s, it has nothing above to come in with; starting
    // at 0 s, nothing below to go out with.
    assert_eq!(
        messages(r#""in": 8"#, ""),
        [
            "the dissolve into clip b needs 0.200s of its source above the stretch it plays backwards, which has 0.000s"
        ]
    );
    assert_eq!(
        messages(r#""in": 0"#, ""),
        [
            "the dissolve out of clip b needs 0.200s of its source below its in, as it plays backwards, which has 0.000s"
        ]
    );
}

#[test]
fn a_transition_is_centred_on_the_cut_and_plays_both_clips() {
    // 0.5 s is 15 frames: 7 before the cut, 8 after.
    let timeline = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2},
                    {"id": "b", "asset": "a", "start": 2, "in": 5, "duration": 2, "transition": {"kind": "dissolve", "duration": 0.5}},
                    {"id": "c", "text": {"content": "x"}, "start": 4, "duration": 1, "transition": {"kind": "wipe", "duration": 0.2, "direction": "up"}}]}]"#,
        )
        .unwrap();
    let track = &timeline.tracks[0];
    let [a, b, c] = &track.clips[..] else {
        panic!()
    };
    let entering = b.transition.as_ref().unwrap();
    assert_eq!((entering.before, entering.after), (7, 8));
    assert_eq!(
        (a.shown(), b.shown(), c.shown()),
        (0..68, 53..123, 117..150)
    );
    assert!(matches!(track.playing(52), Some(Playing::Clip(0, _))));
    let Some(Playing::Transition { from, to, step, .. }) = track.playing(53) else {
        panic!()
    };
    assert_eq!((from.1.id.as_str(), to.1.id.as_str(), step), ("a", "b", 0));
    let Some(Playing::Transition { step, .. }) = track.playing(67) else {
        panic!()
    };
    assert_eq!(step, 14);
    assert!(matches!(track.playing(68), Some(Playing::Clip(1, _))));
    assert_eq!(
        entering.progress(7),
        0.5,
        "the middle frame of an odd length"
    );
    // The outgoing clip plays on past its end, the incoming one starts early.
    assert_eq!(
        a.source_time(66, timeline.fps),
        Time::from_secs_f64(1.0) + timeline.fps.frame_time(66)
    );
    assert_eq!(
        b.source_time(53, timeline.fps),
        Time::from_secs_f64(5.0) - timeline.fps.frame_time(7)
    );
}

#[test]
fn transitions_are_validated_with_what_to_do_about_them() {
    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 0.1, "duration": 2},
                    {"id": "b", "asset": "a", "start": 2, "in": 0.1, "duration": 2, "fade_in": 0.2, "transition": {"kind": "dissolve", "duration": 1}},
                    {"id": "c", "asset": "a", "start": 4.5, "in": 3, "duration": 1, "transition": {"kind": "dip", "duration": 0.5}},
                    {"id": "d", "asset": "a", "start": 5.5, "in": 3, "duration": 0.2, "transition": {"kind": "push", "duration": 1}},
                    {"id": "e", "asset": "a", "start": 5.7, "in": 3, "duration": 1, "transition": {"kind": "slide", "duration": 0}}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "f", "asset": "a", "start": 0, "in": 6, "duration": 3, "fade_out": 1},
                    {"id": "g", "shape": {"size": [1, 1]}, "start": 3, "duration": 1, "transition": {"kind": "dissolve", "duration": 0.4}}]}]"#,
    ));
    assert_eq!(
        found,
        [
            (
                "transition_and_fade",
                "/tracks/0/clips/1/fade_in".to_string()
            ),
            (
                "transition_handles",
                "/tracks/0/clips/1/transition/duration".to_string()
            ),
            (
                "transition_without_previous",
                "/tracks/0/clips/2/transition".to_string()
            ),
            (
                "transition_too_long",
                "/tracks/0/clips/3/transition/duration".to_string()
            ),
            (
                "invalid_value",
                "/tracks/0/clips/4/transition/duration".to_string()
            ),
            (
                "transition_and_fade",
                "/tracks/1/clips/0/fade_out".to_string()
            ),
        ]
    );

    // Missing spare source is measured, with the edit that makes room.
    let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 8, "duration": 1.8},
                    {"id": "b", "asset": "a", "start": 1.8, "in": 0.2, "duration": 2, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap_err();
    assert_eq!(
        issues[0].message,
        "the dissolve into clip b needs 0.500s of its source before its in, which has 0.200s"
    );
    assert_eq!(
        issues[0].hint.as_deref(),
        Some(
            r#"trim 0.300s off its head, keeping it in place: {"op": "trim", "clip": "b", "head": 0.300, "ripple": true}, or make the dissolve at most 0.400s"#
        )
    );
    assert_eq!(
        issues[1].message,
        "the dissolve out of clip a needs 0.500s of its source after its end, which has 0.200s"
    );
    // At speed 2 the same source lasts half as long on the timeline.
    let issues = check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "duration": 1},
                    {"id": "b", "asset": "a", "start": 1, "in": 0.6, "duration": 1, "speed": 2, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap_err();
    assert_eq!(
        issues
            .iter()
            .map(|i| i.message.as_str())
            .collect::<Vec<_>>(),
        ["the dissolve into clip b needs 0.500s of its source before its in, which has 0.300s"]
    );
    // A freeze frame, a still, text and shapes never run out.
    check(
            r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "a", "start": 0, "in": 9.9, "duration": 1, "speed": 0},
                    {"id": "b", "shape": {"size": [1, 1]}, "start": 1, "duration": 1, "transition": {"kind": "dissolve", "duration": 1}}]}]"#,
        )
        .unwrap();
}

#[test]
fn montage_transitions_are_checked_and_take_any_clip() {
    let shapes = |transition: &str| {
        format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "a", "shape": {{"size": [1, 1]}}, "start": 0, "duration": 2}},
                    {{"id": "b", "shape": {{"size": [1, 1]}}, "start": 2, "duration": 2, "transition": {transition}}}]}}]"#
        )
    };
    for fine in [
        r#"{"kind": "zoom", "duration": 0.3}"#,
        r#"{"kind": "zoom", "duration": 0.3, "zoom": "out", "shutter": 2}"#,
        r#"{"kind": "whip", "duration": 0.3, "direction": "down", "shutter": 0}"#,
        r#"{"kind": "spin", "duration": 0.3, "angle": -1440}"#,
    ] {
        check(&shapes(fine)).unwrap_or_else(|issues| panic!("{fine}: {issues:?}"));
    }
    for (wrong, path, hint) in [
        (
            r#"{"kind": "whip", "duration": 0.3, "shutter": 2.5}"#,
            "shutter",
            "1.5 (the default)",
        ),
        (
            r#"{"kind": "zoom", "duration": 0.3, "shutter": -1}"#,
            "shutter",
            "0 does not blur",
        ),
        (
            r#"{"kind": "spin", "duration": 0.3, "angle": 0}"#,
            "angle",
            "-360 the other way",
        ),
        (
            r#"{"kind": "spin", "duration": 0.3, "angle": 2000}"#,
            "angle",
            "a whole turn",
        ),
    ] {
        let issues = check(&shapes(wrong)).unwrap_err();
        assert_eq!(issues.len(), 1, "{wrong}: {issues:?}");
        assert_eq!(issues[0].code, "invalid_value");
        assert_eq!(
            issues[0].path,
            format!("/tracks/0/clips/1/transition/{path}")
        );
        assert!(
            issues[0].hint.as_deref().unwrap().contains(hint),
            "{issues:?}"
        );
    }
    // Like every kind, not with a fade, and only after a clip that ends
    // where it starts.
    let found = codes(check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 2, "fade_out": 0.5},
                {"id": "b", "shape": {"size": [1, 1]}, "start": 2, "duration": 2, "transition": {"kind": "whip", "duration": 0.3}},
                {"id": "c", "shape": {"size": [1, 1]}, "start": 5, "duration": 1, "transition": {"kind": "spin", "duration": 0.3}}]}]"#,
    ));
    assert_eq!(
        found,
        [
            (
                "transition_and_fade",
                "/tracks/0/clips/0/fade_out".to_string()
            ),
            (
                "transition_without_previous",
                "/tracks/0/clips/2/transition".to_string()
            ),
        ]
    );
    // They move the whole picture an adjustment clip makes, as a dissolve
    // mixes it: unlike slide and push, adjustment clips may use them.
    check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 4}]},
            {"id": "v2", "kind": "video", "clips": [
                {"id": "x", "adjustment": {}, "start": 0, "duration": 2, "grade": {"brightness": 0.2}},
                {"id": "y", "adjustment": {}, "start": 2, "duration": 2, "transition": {"kind": "zoom", "duration": 0.4}}]}]"#,
    )
    .unwrap();
}

/// Like `check`, with extra output fields.
fn check_output(output: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
    let json = format!(
        r#"{{"version": 1, "output": {{"width": 1920, "height": 1080, "fps": 30{output}}},
                "assets": {{"music": {{"path": "music.mp3"}}}}, "tracks": {tracks}}}"#
    );
    let project: Project = serde_json::from_str(&json).unwrap();
    resolve(&project, Path::new("/proj"), &mut |_| {
        Ok(media(60.0, false, true))
    })
}

#[test]
fn ducking_limiter_and_loudness_resolve_and_are_validated() {
    let song = r#"[{"id": "song", "asset": "music", "start": 0, "duration": 5}]"#;
    let timeline = check_output(
            r#", "loudness": -14"#,
            &format!(
                r#"[{{"id": "voice", "kind": "audio", "clips": []}},
                    {{"id": "m", "kind": "audio", "duck": {{"under": ["voice"], "amount_db": -9}}, "clips": {song}}}]"#
            ),
        )
        .unwrap();
    assert_eq!(timeline.loudness, Some(-14.0));
    assert_eq!(
        timeline.limiter,
        Some(project::Limiter::default()),
        "a loudness target brings the limiter with it"
    );
    let duck = timeline.tracks[1].duck.as_ref().unwrap();
    assert_eq!(
        (
            duck.under.as_slice(),
            duck.amount_db,
            duck.attack,
            duck.hold,
            duck.release
        ),
        (&[0][..], -9.0, 0.1, 0.25, 0.5)
    );
    assert!(timeline.tracks[0].duck.is_none());
    assert_eq!(
        check_output(
            "",
            &format!(r#"[{{"id": "m", "kind": "audio", "clips": {song}}}]"#)
        )
        .unwrap()
        .limiter,
        None
    );

    let issues = check_output(
            r#", "loudness": 3, "limiter": {"ceiling_db": 0.5, "release": 0}"#,
            &format!(
                r#"[{{"id": "m", "kind": "audio", "duck": {{"under": ["m", "nope"], "amount_db": 6, "attack": -1, "threshold_db": 5}}, "clips": {song}}},
                    {{"id": "n", "kind": "audio", "duck": {{"under": []}}, "clips": []}}]"#
            ),
        )
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/output/limiter/ceiling_db"),
            ("invalid_value", "/output/limiter/release"),
            ("invalid_value", "/output/loudness"),
            ("duck_under_itself", "/tracks/0/duck/under/0"),
            ("unknown_track", "/tracks/0/duck/under/1"),
            ("invalid_value", "/tracks/0/duck/amount_db"),
            ("invalid_value", "/tracks/0/duck/threshold_db"),
            ("invalid_value", "/tracks/0/duck/attack"),
            ("invalid_value", "/tracks/1/duck/under"),
        ]
    );
    assert_eq!(issues[4].hint.as_deref(), Some("tracks: n"));
    assert_eq!(
        issues[5].hint.as_deref(),
        Some("ducking lowers the sound: use -6")
    );
}

#[test]
fn sound_processing_resolves_and_is_validated() {
    let timeline = check_output(
            r#", "sample_rate": 44100"#,
            r#"[{"id": "m", "kind": "audio", "audio": {"highpass": 80, "compressor": {}},
                 "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 5,
                            "audio": {"channels": "left", "gate": {}, "eq": [{"freq": 3000, "gain_db": 2}],
                                      "pan": [{"t": 0, "v": -1}, {"t": 5, "v": 1}]}}]}]"#,
        )
        .unwrap();
    let (track, clip) = (&timeline.tracks[0], &timeline.tracks[0].clips[0]);
    assert_eq!(track.audio.highpass, Some(80.0));
    assert_eq!(track.audio.compressor, Some(project::Compressor::default()));
    assert_eq!(clip.audio.channels, project::Channels::Left);
    assert_eq!(clip.audio.gate, Some(project::Gate::default()));
    assert_eq!(clip.audio.eq[0].kind, project::EqKind::Peak);
    assert_eq!(clip.pan_at(75.0, timeline.fps), 0.0);
    assert!(!clip.is_steady(), "an animated pan");
    let text = crate::describe::overview(&timeline, None);
    assert!(
        text.contains("m audio highpass 80Hz compressor -20dB 3:1\n")
            && text.contains("channels left eq 1 band gate -50dB pan animated"),
        "{text}"
    );

    let issues = check_output(
            r#", "sample_rate": 44100"#,
            r#"[{"id": "m", "kind": "audio", "audio": {"highpass": 5000, "lowpass": 4000, "gate": {"range_db": 10}},
                 "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 5,
                            "audio": {"pan": 2, "lowpass": 30000,
                                      "eq": [{"kind": "high_shelf", "freq": 0, "gain_db": 40, "q": 0}],
                                      "gate": {"hold": -1},
                                      "compressor": {"ratio": 0.5, "threshold_db": 3, "release": 0, "knee_db": 30, "makeup_db": -1}}}]}]"#,
        )
        .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/audio/gate/range_db"),
            ("invalid_value", "/tracks/0/audio/lowpass"),
            ("invalid_value", "/tracks/0/clips/0/audio/pan"),
            ("invalid_value", "/tracks/0/clips/0/audio/lowpass"),
            ("invalid_value", "/tracks/0/clips/0/audio/eq/0/freq"),
            ("invalid_value", "/tracks/0/clips/0/audio/eq/0/gain_db"),
            ("invalid_value", "/tracks/0/clips/0/audio/eq/0/q"),
            ("invalid_value", "/tracks/0/clips/0/audio/gate/hold"),
            (
                "invalid_value",
                "/tracks/0/clips/0/audio/compressor/threshold_db"
            ),
            ("invalid_value", "/tracks/0/clips/0/audio/compressor/ratio"),
            (
                "invalid_value",
                "/tracks/0/clips/0/audio/compressor/release"
            ),
            (
                "invalid_value",
                "/tracks/0/clips/0/audio/compressor/makeup_db"
            ),
            (
                "invalid_value",
                "/tracks/0/clips/0/audio/compressor/knee_db"
            ),
        ]
    );
    let lowpass = &issues[3];
    assert!(
        lowpass.message.contains("must be between 1 and 21609")
            && lowpass
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("22050 Hz")),
        "{lowpass:?}"
    );
    assert!(
        issues[1].message.contains("not above highpass"),
        "{:?}",
        issues[1]
    );
    // Unknown fields are typos, not settings.
    let json = r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
            "tracks": [{"id": "m", "kind": "audio", "audio": {"pan": 1}, "clips": []}]}"#;
    assert!(Project::parse(json).is_err(), "pan is for clips");
}

#[test]
fn rejects_an_empty_project_and_unknown_fields() {
    assert_eq!(
        codes(check("[]")),
        [("empty_timeline", "/tracks".to_string())]
    );
    let error = serde_json::from_str::<Project>(
        r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30, "frames": 3}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("unknown field `frames`"), "{error}");
}

#[test]
fn a_value_that_does_not_fit_is_pointed_at_with_a_hint() {
    let read = |clip: &str| {
        Project::read_json(&format!(
            r#"{{"version": 1, "output": {{"width": 2, "height": 2, "fps": 30}},
                "tracks": [{{"id": "v", "kind": "video", "clips": [{clip}]}}]}}"#
        ))
        .unwrap_err()
    };
    // Keyframes on a setting that takes one value.
    let issue = read(
        r#"{"id": "a", "shape": {"view": [{"t": 0, "v": [0, 0, 1, 1]}, {"t": 1, "v": [0, 0, 2, 2]}]}, "start": 0, "duration": 1}"#,
    );
    assert_eq!(
        (issue.code, issue.path.as_str()),
        ("invalid_json", "/tracks/0/clips/0/shape/view/0")
    );
    let hint = issue.hint.unwrap();
    assert!(hint.contains("`view` cannot be animated"), "{hint}");
    // A value that is neither one of the setting's nor keyframes.
    let issue = read(r#"{"id": "a", "shape": {}, "start": 0, "duration": 1, "opacity": [2, 1]}"#);
    assert_eq!(issue.path, "/tracks/0/clips/0/opacity");
    assert!(
        issue
            .message
            .starts_with("neither a value of this setting nor keyframes"),
        "{}",
        issue.message
    );
    assert!(
        issue
            .hint
            .unwrap()
            .starts_with("`opacity` takes one value, or keyframes")
    );
    // A field that does not exist is named in the path; trailing text is
    // refused as `parse` refuses it.
    let issue = read(r#"{"id": "a", "shape": {}, "start": 0, "duration": 1, "bogus": [0, 0]}"#);
    assert_eq!(
        (issue.path.as_str(), issue.hint),
        ("/tracks/0/clips/0/bogus", None)
    );
    let valid = r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30}}"#;
    assert!(Project::read_json(valid).is_ok());
    assert!(Project::read_json(&format!("{valid} {{}}")).is_err());
}

#[test]
fn a_shake_is_checked_kept_where_it_moves_and_added_to_the_pose() {
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "hit", "shape": {"size": [1, 1]}, "start": 0, "duration": 1,
                     "position": [0.1, 0], "rotation": 10,
                     "shake": {"amount": [{"t": 0, "v": 0.02}, {"t": 0.25, "v": 0, "ease": "out"}],
                               "rotation": [{"t": 0, "v": 1}, {"t": 0.25, "v": 0}]}},
                    {"id": "calm", "shape": {"size": [1, 1]}, "start": 1, "duration": 1,
                     "shake": {"amount": 0}}]},
                {"id": "v2", "kind": "video", "clips": [
                    {"id": "all", "adjustment": {}, "start": 0, "duration": 1, "shake": {}}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "song", "asset": "music", "start": 0, "duration": 2, "shake": {}}]}]"#,
    )
    .expect("like other picture settings, a shake is ignored on an audio track");
    let (hit, calm) = (&timeline.tracks[0].clips[0], &timeline.tracks[0].clips[1]);
    let all = &timeline.tracks[1].clips[0];
    assert!(hit.shake.is_some() && !hit.is_steady());
    assert!(
        calm.shake.is_none() && calm.is_steady(),
        "a still shake is none"
    );
    assert!(all.moves_beneath());
    // While it shakes, the jolt adds to the pose; once it has died away,
    // the pose is the clip's own.
    let size = (1920, 1080);
    let shaken = hit.pose_at(0.05, size);
    let jolt = hit.shake.as_ref().unwrap().at(0.05);
    assert!((shaken.position[0] - (0.1 + 2.0 * jolt.offset[0] * 1080.0 / 1920.0)).abs() < 1e-12);
    assert!((shaken.position[1] - 2.0 * jolt.offset[1]).abs() < 1e-12);
    assert!((shaken.rotation - 10.0 - jolt.rotation).abs() < 1e-12 && shaken.rotation != 10.0);
    assert_eq!(
        hit.pose_at(0.5, size),
        Pose {
            scale: [1.0, 1.0],
            position: [0.1, 0.0],
            anchor: [0.0, 0.0],
            rotation: 10.0
        }
    );
    // Off at the edge of every range, with a hint.
    let issues = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 1,
                     "shake": {"amount": 0.6, "rotation": -1, "scale": [{"t": 1, "v": 0}, {"t": 0, "v": 0.1}],
                               "frequency": 0}}]}]"#,
    )
    .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/0/shake/amount"),
            ("invalid_value", "/tracks/0/clips/0/shake/rotation"),
            ("invalid_animation", "/tracks/0/clips/0/shake/scale"),
            ("invalid_value", "/tracks/0/clips/0/shake/frequency"),
        ]
    );
    assert!(issues.iter().all(|issue| issue.hint.is_some()));
    assert_eq!(
        issues[0].message,
        "clip a: shake amount must be between 0 and 0.5"
    );
}

/// Resolves `tracks` in a project whose output has `output` added, with
/// a video asset `a` and a song `music`.
fn check_with_output(output: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
    let json = format!(
        r#"{{"version": 1,
                "output": {{"width": 1920, "height": 1080, "fps": 30{output}}},
                "assets": {{"a": {{"path": "a.mp4"}}, "music": {{"path": "music.mp3"}}}},
                "tracks": {tracks}}}"#
    );
    let project: Project = serde_json::from_str(&json).unwrap();
    resolve(&project, Path::new("/proj"), &mut |path| match path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
    {
        "a.mp4" => Ok(media(10.0, true, true)),
        _ => Ok(media(60.0, false, true)),
    })
}

#[test]
fn motion_blur_comes_from_the_clip_or_the_project_and_is_checked() {
    let tracks = r#"[{"id": "v1", "kind": "video", "clips": [
                    {"id": "plain", "asset": "a", "start": 0, "duration": 1},
                    {"id": "own", "asset": "a", "start": 1, "duration": 1, "motion_blur": {"footage": false}},
                    {"id": "off", "asset": "a", "start": 2, "duration": 1, "motion_blur": {"shutter": 0}},
                    {"id": "frozen", "asset": "a", "start": 3, "duration": 1, "speed": 0},
                    {"id": "title", "text": {"content": "Hi"}, "start": 4, "duration": 1,
                     "position": [{"t": 0, "v": [-1, 0]}, {"t": 1, "v": [0, 0]}]},
                    {"id": "card", "shape": {"size": [1, 1]}, "start": 5, "duration": 1}]},
                {"id": "m", "kind": "audio", "clips": [
                    {"id": "song", "asset": "music", "start": 0, "duration": 2}]}]"#;
    let timeline = check_with_output(r#", "motion_blur": {"shutter": 1}"#, tracks).unwrap();
    let clip = |id: &str| {
        timeline
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .find(|clip| clip.id == id)
            .unwrap()
    };
    // The project's where a clip has none; a clip's own whole, its
    // defaults included; off where its shutter is 0, and on audio tracks.
    assert_eq!(
        clip("plain").motion_blur.as_ref().unwrap().shutter_at(0.0),
        1.0
    );
    assert!(clip("plain").blurs_footage() && !clip("plain").blurs_motion());
    let own = clip("own").motion_blur.as_ref().unwrap();
    assert_eq!((own.shutter_at(0.0), own.footage), (0.5, false));
    assert!(!clip("own").blurs_footage());
    assert!(clip("off").motion_blur.is_none());
    assert!(
        !clip("frozen").blurs_footage(),
        "a freeze frame does not move"
    );
    assert!(clip("title").blurs_motion() && !clip("title").blurs_footage());
    assert!(!clip("card").blurs_motion(), "a still shape goes nowhere");
    assert!(clip("song").motion_blur.is_none());
    // Without a project default, nothing.
    let timeline = check(tracks).unwrap();
    assert!(timeline.tracks[0].clips[0].motion_blur.is_none());
    // An animated shutter makes a clip unsteady; a fixed one does not.
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "motion_blur": {}},
                {"id": "b", "shape": {"size": [1, 1]}, "start": 1, "duration": 1,
                 "motion_blur": {"shutter": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}}]}]"#,
    )
    .unwrap();
    assert!(timeline.tracks[0].clips[0].is_steady());
    assert!(!timeline.tracks[0].clips[1].is_steady());
    // Off its range, on a clip and on the project, with hints.
    let issues = check_with_output(
        r#", "motion_blur": {"shutter": -1}"#,
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "motion_blur": {"shutter": 2.5}},
                {"id": "b", "shape": {"size": [1, 1]}, "start": 1, "duration": 1,
                 "motion_blur": {"shutter": [{"t": 1, "v": 0}, {"t": 0, "v": 1}]}}]}]"#,
    )
    .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/output/motion_blur/shutter"),
            ("invalid_value", "/tracks/0/clips/0/motion_blur/shutter"),
            ("invalid_animation", "/tracks/0/clips/1/motion_blur/shutter"),
        ]
    );
    assert!(issues.iter().all(|issue| issue.hint.is_some()));
    assert_eq!(
        issues[1].message,
        "clip a: motion_blur shutter must be between 0 and 2"
    );
}

/// Like [`check_with`], with the project's `styles` too.
fn check_styles(styles: &str, compositions: &str, tracks: &str) -> Result<Timeline, Vec<Issue>> {
    let json = format!(
        r#"{{"version": 1,
                "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "styles": {styles},
                "compositions": {compositions},
                "tracks": {tracks}}}"#
    );
    let project: Project = serde_json::from_str(&json).unwrap();
    resolve(&project, Path::new("/proj"), &mut |_| {
        Err("No such file or directory".into())
    })
}

/// The resolved text of clip `id`, wherever it is.
fn text_of<'t>(timeline: &'t Timeline, id: &str) -> &'t Text {
    let mut all = timeline.all_clips();
    for nested in timeline.compositions.values() {
        all.extend(nested.all_clips());
    }
    match all.into_iter().find(|(_, clip)| clip.id == id) {
        Some((
            _,
            Clip {
                source: Source::Text { text, .. },
                ..
            },
        )) => text,
        _ => panic!("no text clip {id}"),
    }
}

#[test]
fn a_style_gives_its_fields_to_the_text_that_does_not_set_them() {
    let timeline = check_styles(
        r##"{"big": {"size": 0.1, "color": "#ff0000", "outline": 0.1, "align": "left",
                     "background": "#000000", "highlight_color": "#00ff00"}}"##,
        "{}",
        r#"[{"id": "v", "kind": "video", "clips": [
            {"id": "only", "start": 0, "duration": 1, "text": {"style": "big", "content": "a"}},
            {"id": "mine", "start": 1, "duration": 1, "text": {"style": "big", "content": "b", "size": 0.2}},
            {"id": "default", "start": 2, "duration": 1,
             "text": {"style": "big", "content": "c", "size": 0.06, "align": "center", "outline": 0}},
            {"id": "plain", "start": 3, "duration": 1, "text": {"content": "d"}}]}]"#,
    )
    .unwrap();
    let only = text_of(&timeline, "only");
    assert_eq!(only.size, 0.1);
    assert_eq!(only.color, Animated::Fixed(project::Color([255, 0, 0])));
    assert_eq!((only.outline, only.align), (0.1, project::Align::Left));
    assert_eq!(only.background, Some(project::Color([0, 0, 0])));
    assert_eq!(only.highlight_color, project::Color([0, 255, 0]));
    assert_eq!(only.style.as_deref(), Some("big"));
    // A field of the clip's own wins, the others still come from the style.
    let mine = text_of(&timeline, "mine");
    assert_eq!(mine.size, 0.2);
    assert_eq!(mine.color, Animated::Fixed(project::Color([255, 0, 0])));
    // Set to its default on purpose, it still wins.
    let default = text_of(&timeline, "default");
    assert_eq!(default.size, 0.06);
    assert_eq!(
        (default.outline, default.align),
        (0.0, project::Align::Center)
    );
    assert_eq!(default.color, Animated::Fixed(project::Color([255, 0, 0])));
    // Without a style nothing changes.
    let plain = text_of(&timeline, "plain");
    assert_eq!(
        (plain.size, plain.outline, plain.background),
        (0.06, 0.0, None)
    );
    assert_eq!(timeline.unused_styles, Vec::<String>::new());
}

#[test]
fn a_style_shows_the_same_text_as_its_fields_written_out() {
    let clip = |text: &str| {
        format!(
            r#"[{{"id": "v", "kind": "video", "clips": [
                {{"id": "t", "start": 0, "duration": 1, "position": [0, 0.8], "text": {text}}}]}}]"#
        )
    };
    let styled = check_styles(
        r##"{"cap": {"font": "f.ttf", "size": 0.07, "outline": 0.14,
                     "color": [{"t": 0, "v": "#ffffff"}, {"t": 1, "v": "#ff0000"}],
                     "karaoke": {"entrance": "pop", "active_color": "#ffd400"}}}"##,
        "{}",
        &clip(r#"{"style": "cap", "words": [{"text": "Hi", "start": 0, "end": 0.5}]}"#),
    );
    let inline = check_styles(
        "{}",
        "{}",
        &clip(
            r##"{"font": "f.ttf", "size": 0.07, "outline": 0.14,
                 "color": [{"t": 0, "v": "#ffffff"}, {"t": 1, "v": "#ff0000"}],
                 "karaoke": {"entrance": "pop", "active_color": "#ffd400"},
                 "words": [{"text": "Hi", "start": 0, "end": 0.5}]}"##,
        ),
    );
    // Both fail alike on the missing font only; the style's at the style.
    assert_eq!(
        codes(styled),
        [("font_unreadable", "/styles/cap/font".to_string())]
    );
    assert_eq!(
        codes(inline),
        [("font_unreadable", "/tracks/0/clips/0/text/font".to_string())]
    );
    // Without the font, what is drawn (and keys the render) is the same.
    let styled = check_styles(
        r##"{"cap": {"size": 0.07, "outline": 0.14, "karaoke": {"entrance": "pop"}}}"##,
        "{}",
        &clip(r#"{"style": "cap", "words": [{"text": "Hi", "start": 0, "end": 0.5}]}"#),
    )
    .unwrap();
    let inline = check_styles(
        "{}",
        "{}",
        &clip(
            r#"{"size": 0.07, "outline": 0.14, "karaoke": {"entrance": "pop"},
                "words": [{"text": "Hi", "start": 0, "end": 0.5}]}"#,
        ),
    )
    .unwrap();
    assert_eq!(
        format!("{:?}", text_of(&styled, "t")),
        format!("{:?}", text_of(&inline, "t"))
    );
}

#[test]
fn a_style_karaoke_is_taken_whole_and_only_by_timed_words() {
    let timeline = check_styles(
        r##"{"cap": {"karaoke": {"entrance": "pop", "active_color": "#ff0000"}}}"##,
        "{}",
        r#"[{"id": "v", "kind": "video", "clips": [
            {"id": "timed", "start": 0, "duration": 1,
             "text": {"style": "cap", "words": [{"text": "a", "start": 0, "end": 0.5}]}},
            {"id": "own", "start": 1, "duration": 1,
             "text": {"style": "cap", "words": [{"text": "b", "start": 0, "end": 0.5}],
                      "karaoke": {"active_scale": 1.2}}},
            {"id": "title", "start": 2, "duration": 1, "text": {"style": "cap", "content": "c"}}]}]"#,
    )
    .unwrap();
    let timed = text_of(&timeline, "timed").karaoke.clone().unwrap();
    assert_eq!(timed.entrance, project::Entrance::Pop);
    assert_eq!(timed.active_color, project::Color([255, 0, 0]));
    // The clip's own replaces the style's whole: nothing of it is merged.
    let own = text_of(&timeline, "own").karaoke.clone().unwrap();
    assert_eq!(own.active_scale, 1.2);
    assert_eq!(own.entrance, project::Entrance::None);
    assert_eq!(own.active_color, project::Color([0xff, 0xd4, 0x00]));
    // A title has no words to say: no karaoke, and no problem either.
    assert!(text_of(&timeline, "title").karaoke.is_none());
}

#[test]
fn clips_inside_compositions_use_the_project_styles() {
    let timeline = check_styles(
        r#"{"title": {"size": 0.12}, "spare": {}}"#,
        r#"{"lower": {"params": {"name": "Ann"}, "tracks": [{"id": "l", "kind": "video", "clips": [
            {"id": "n", "start": 0, "duration": 1, "text": {"style": "title", "content": "${name}"}}]}]}}"#,
        r#"[{"id": "v", "kind": "video", "clips": [
            {"id": "play", "composition": "lower", "start": 0, "duration": 1, "params": {"name": "Bo"}}]}]"#,
    )
    .unwrap();
    let text = text_of(&timeline, "n");
    assert_eq!((text.size, text.content.as_str()), (0.12, "Bo"));
    assert_eq!(timeline.unused_styles, ["spare"]);
}

#[test]
fn styles_are_checked_where_they_are_defined() {
    let tracks = |style: &str| {
        format!(
            r#"[{{"id": "v", "kind": "video", "clips": [
                {{"id": "t", "start": 0, "duration": 1, "text": {{"style": "{style}", "content": "a"}}}}]}}]"#
        )
    };
    let issues = check_styles(r#"{"cap": {}, "big": {}}"#, "{}", &tracks("nope")).unwrap_err();
    assert_eq!(issues.len(), 1);
    assert_eq!(
        (issues[0].code, issues[0].path.as_str()),
        ("unknown_style", "/tracks/0/clips/0/text/style")
    );
    assert!(issues[0].hint.as_deref().unwrap().contains("big, cap"));

    // Each wrong value once, at the style, with the code it has on a clip.
    let broken = r#"{"cap": {"size": 2, "outline": 0.9, "line_height": -1,
        "karaoke": {"active_scale": 5}, "color": [], "letter_spacing": 2,
        "shadow": {"blur": 3, "offset": [0, 4], "opacity": -1}}}"#;
    let mut found = codes(check_styles(broken, "{}", &tracks("cap")));
    found.sort();
    let mut expected = vec![
        ("invalid_animation", "/styles/cap/color".to_string()),
        (
            "invalid_value",
            "/styles/cap/karaoke/active_scale".to_string(),
        ),
        ("invalid_value", "/styles/cap/line_height".to_string()),
        ("invalid_value", "/styles/cap/letter_spacing".to_string()),
        ("invalid_value", "/styles/cap/shadow/blur".to_string()),
        ("invalid_value", "/styles/cap/shadow/offset".to_string()),
        ("invalid_value", "/styles/cap/shadow/opacity".to_string()),
        ("invalid_value", "/styles/cap/outline".to_string()),
        ("invalid_value", "/styles/cap/size".to_string()),
    ];
    expected.sort();
    assert_eq!(found, expected);
    // Unknown fields are refused like anywhere in the format.
    let json = r#"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30},
        "styles": {"cap": {"content": "no"}}}"#;
    assert!(Project::parse(json).is_err());
}

#[test]
fn a_text_written_with_a_default_keeps_it_and_one_without_styles_is_unchanged() {
    let json = r#"{"style": "cap", "content": "a", "size": 0.06, "outline": 0}"#;
    let text: Text = serde_json::from_str(json).unwrap();
    assert_eq!(
        serde_json::to_string(&text).unwrap(),
        r#"{"style":"cap","content":"a","size":0.06,"outline":0.0}"#
    );
    // `null` is the same as leaving it out.
    let text: Text = serde_json::from_str(r#"{"content": "a", "size": null}"#).unwrap();
    assert_eq!(serde_json::to_string(&text).unwrap(), r#"{"content":"a"}"#);
    // A project without styles writes none.
    let project = Project::parse(
        r##"{"version": 1, "output": {"width": 2, "height": 2, "fps": 30}, "tracks": [
            {"id": "v", "kind": "video", "clips": [{"id": "t", "start": 0, "duration": 1,
             "text": {"content": "a", "color": "#ff0000", "outline": 0.1}}]}]}"##,
    )
    .unwrap();
    assert!(!project.to_json().contains("styles"));
    assert!(!project.to_json().contains("style"));
}

#[test]
fn a_font_is_a_file_or_a_family_name() {
    let base = Path::new("/nonexistent");
    for path in ["Anton.ttf", "fonts/Inter", "A.OTF", "x.ttc", "c:\\f.bin"] {
        assert!(crate::timeline::font_is_path(path, base), "{path}");
    }
    for name in [
        "Inter",
        "Inter Bold",
        "DejaVu Sans Mono",
        "Inter-Bold",
        "Inter 600",
    ] {
        assert!(!crate::timeline::font_is_path(name, base), "{name}");
    }
    // A name is not a missing file, in a style or a text; it is looked for
    // in the project's fonts folder, then its `fonts` list.
    let timeline = check_styles(
        r#"{"cap": {"font": "Inter Bold"}}"#,
        "{}",
        r#"[{"id": "v", "kind": "video", "clips": [
            {"id": "a", "start": 0, "duration": 1, "text": {"style": "cap", "content": "Hi"}},
            {"id": "b", "start": 1, "duration": 1, "text": {"font": "Inter", "content": "Hi"}}]}]"#,
    )
    .unwrap();
    let font = |id: &str| match &timeline
        .all_clips()
        .into_iter()
        .find(|(_, c)| c.id == id)
        .unwrap()
        .1
        .source
    {
        Source::Text { font, .. } => font.clone(),
        _ => unreachable!(),
    };
    let named = |query: &str| {
        Some(crate::timeline::Font::Named {
            query: query.into(),
            dirs: vec![PathBuf::from("/proj/fonts")],
            found: None,
        })
    };
    assert_eq!(font("a"), named("Inter Bold"));
    assert_eq!(font("b"), named("Inter"));
    assert_eq!(font("b").unwrap().face(), None);
    // A listed folder that is not there is an error, like a missing file.
    let project: Project = serde_json::from_str(
        r#"{"version": 1, "output": {"width": 64, "height": 36, "fps": 10}, "fonts": ["../shared/fonts"]}"#,
    )
    .unwrap();
    assert_eq!(
        codes(resolve(
            &project,
            Path::new("/proj"),
            &mut |_| unreachable!()
        )),
        [("font_unreadable", "/fonts/0".to_string())]
    );
}

#[test]
fn words_with_fonts_resolve_and_a_number_can_sit_in_a_word() {
    let text = |text: &str| {
        check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                    {{"id": "t", "start": 0, "duration": 2, "text": {text}}}]}}]"#
        ))
    };
    let timeline = text(
        r#"{"content": "Save 50% now", "font": "Inter",
            "words": [{"text": "Save"}, {"text": "50%", "font": "Inter Black"}]}"#,
    )
    .unwrap();
    let Source::Text { word_fonts, .. } = &timeline.tracks[0].clips[0].source else {
        panic!("not text");
    };
    assert_eq!(
        word_fonts,
        &[
            None,
            Some(crate::timeline::Font::Named {
                query: "Inter Black".into(),
                dirs: vec![PathBuf::from("/proj/fonts")],
                found: None,
            })
        ]
    );
    // Without a word font, none are kept.
    let timeline = text(r#"{"content": "a b", "words": [{"text": "b", "size": 2}]}"#).unwrap();
    let Source::Text { word_fonts, .. } = &timeline.tracks[0].clips[0].source else {
        panic!("not text");
    };
    assert!(word_fonts.is_empty());

    let found = |json: &str| codes(text(json));
    let at = |field: &str| format!("/tracks/0/clips/0/text/{field}");
    assert_eq!(
        found(r#"{"content": "a b", "words": [{"text": "b", "font": "fonts/Gone.ttf"}]}"#),
        [("font_unreadable", at("words/0/font"))]
    );
    // A number inside a word, or in words alone, is fine; with words that
    // have times, or cut through by a word, it is not.
    let number = r#""number": {"value": [{"t": 0, "v": 0}, {"t": 1, "v": 50}]}"#;
    for fine in [
        format!(
            r##"{{"content": "Save {{#}}% now", "words": [{{"text": "{{#}}%", "color": "#ff0000"}}], {number}}}"##
        ),
        format!(r#"{{"words": [{{"text": "Save"}}, {{"text": "{{#}}%", "size": 2}}], {number}}}"#),
    ] {
        assert!(text(&fine).is_ok(), "{fine}");
    }
    assert_eq!(
        found(&format!(
            r#"{{"words": [{{"text": "{{#}}", "start": 0, "end": 1}}], {number}}}"#
        )),
        [("number_with_words", at("number"))]
    );
    assert_eq!(
        found(&format!(
            r#"{{"content": "x {{#}}", "words": [{{"text": "x {{"}}], {number}}}"#
        )),
        [("invalid_value", at("words/0/text"))]
    );
    assert_eq!(
        found(&format!(r#"{{"words": [{{"text": "Save"}}], {number}}}"#)),
        [("invalid_value", at("content"))]
    );
}

#[test]
fn text_animation_is_checked_and_styles_carry_it() {
    let tracks = |text: &str, duration: f64| {
        format!(
            r#"[{{"id": "v", "kind": "video", "clips": [
                {{"id": "t", "start": 0, "duration": {duration}, "text": {{{text}}}}}]}}]"#
        )
    };
    let path = |field: &str| format!("/tracks/0/clips/0/text/{field}");
    let found = |styles: &str, text: &str, duration: f64| {
        let mut found = codes(check_styles(styles, "{}", &tracks(text, duration)));
        found.sort();
        found
    };
    // Wrong values, with where they are.
    assert_eq!(
        found(
            "{}",
            r#""content": "a", "animate": {"in": {"duration": 0}, "out": {"preset": "rise", "stagger": 2}}"#,
            2.0
        ),
        [
            ("invalid_value", path("animate/in/duration")),
            ("invalid_value", path("animate/out/stagger")),
        ]
    );
    // Not with words or a number; not longer than the clip.
    let fixed = [
        (r#""words": [{"text": "a"}]"#, "animate_with_words"),
        (r#""number": {"value": 3}"#, "animate_with_number"),
    ];
    for (with, code) in fixed {
        let text = format!(r#""content": "{{#}} a", {with}, "animate": {{"in": "fade"}}"#);
        assert!(
            found("{}", &text, 2.0).contains(&(code, path("animate"))),
            "{code}"
        );
    }
    assert_eq!(
        found(
            "{}",
            r#""content": "a", "animate": {"in": "rise", "out": "rise"}"#,
            1.5
        ),
        [("animate_too_long", path("animate"))]
    );

    // A style carries it, wrong values reported there; `{}` on a clip
    // turns it off.
    let styles = r#"{"title": {"animate": {"in": "typewriter"}}}"#;
    let timeline = check_styles(
        styles,
        "{}",
        &tracks(r#""style": "title", "content": "a""#, 2.0),
    )
    .unwrap();
    assert!(text_of(&timeline, "t").animation().is_some());
    assert_eq!(
        crate::describe::text_summary(text_of(&timeline, "t")),
        r#"text "a" style title animate in typewriter"#
    );
    let timeline = check_styles(
        styles,
        "{}",
        &tracks(r#""style": "title", "content": "a", "animate": {}"#, 2.0),
    )
    .unwrap();
    assert!(text_of(&timeline, "t").animation().is_none());
    assert_eq!(
        found(
            r#"{"title": {"animate": {"out": {"scale": 9}}}}"#,
            r#""style": "title", "content": "a""#,
            2.0
        ),
        [(
            "invalid_value",
            "/styles/title/animate/out/scale".to_string()
        )]
    );
}

#[test]
fn mattes_and_luma_keys_resolve_and_are_validated() {
    let timeline = check_with(
        r#"{"inner": {"tracks": [
            {"id": "in_shown", "kind": "video", "clips": [
                {"id": "in_a", "shape": {"size": [1, 1]}, "start": 0, "duration": 1,
                 "matte": {"track": "in_words"}}]},
            {"id": "in_words", "kind": "video", "clips": [
                {"id": "in_t", "shape": {"size": [0.5, 0.5]}, "start": 0, "duration": 1}]}]}}"#,
        r#"[{"id": "v1", "kind": "video", "clips": [
                {"id": "shot", "asset": "a", "start": 0, "duration": 2,
                 "matte": {"track": "words", "from": "luma", "invert": true},
                 "luma_key": {"keep": "dark", "softness": [{"t": 0, "v": 0}, {"t": 2, "v": 0.5}]}},
                {"id": "nest", "composition": "inner", "start": 2, "duration": 1}]},
            {"id": "words", "kind": "video", "clips": [
                {"id": "t", "shape": {"size": [0.5, 0.5]}, "start": 0, "duration": 1}]}]"#,
    )
    .unwrap();
    let shot = &timeline.tracks[0].clips[0];
    let matte = shot.matte.as_ref().unwrap();
    assert_eq!((matte.track, matte.track_id.as_str()), (1, "words"));
    assert!(matte.invert && matte.from == project::MatteFrom::Luma);
    assert!(timeline.tracks[1].matte && !timeline.tracks[0].matte);
    let key = shot.luma_key.as_ref().unwrap();
    assert_eq!((key.threshold.fixed(), key.unmultiply), (Some(0.1), true));
    assert!(!shot.is_steady(), "an animated key changes the picture");
    let Source::Composition(nested) = &timeline.tracks[0].clips[1].source else {
        unreachable!()
    };
    assert!(nested.timeline.tracks[1].matte, "inside a composition too");
    assert_eq!(
        nested.timeline.tracks[0].clips[0]
            .matte
            .as_ref()
            .unwrap()
            .track,
        1
    );

    let issues = check(
        r##"[{"id": "v1", "kind": "video", "clips": [
                {"id": "a", "asset": "a", "start": 0, "duration": 1, "matte": {"track": "nowhere"}},
                {"id": "b", "asset": "a", "start": 1, "duration": 1, "matte": {"track": "v1"}},
                {"id": "c", "asset": "a", "start": 2, "duration": 1, "matte": {"track": "m"}},
                {"id": "d", "adjustment": {}, "start": 3, "duration": 1, "matte": {"track": "v2"},
                 "luma_key": {}},
                {"id": "e", "text": {"content": "Hi"}, "start": 4, "duration": 1,
                 "luma_key": {"threshold": 2}},
                {"id": "f", "asset": "a", "start": 5, "duration": 1, "matte": {"track": "v2"}}]},
            {"id": "v2", "kind": "video", "clips": [
                {"id": "g", "shape": {"size": [1, 1]}, "start": 0, "duration": 1, "matte": {"track": "v3"}},
                {"id": "h", "adjustment": {}, "start": 1, "duration": 1}]},
            {"id": "v3", "kind": "video", "clips": []},
            {"id": "m", "kind": "audio", "clips": [
                {"id": "i", "asset": "music", "start": 0, "duration": 1, "matte": {"track": "nowhere"}}]}]"##,
    )
    .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("invalid_value", "/tracks/0/clips/3/luma_key"),
            ("invalid_value", "/tracks/0/clips/3/matte"),
            ("invalid_value", "/tracks/0/clips/4/luma_key/threshold"),
            ("invalid_value", "/tracks/0/clips/4/luma_key"),
            ("unknown_track", "/tracks/0/clips/0/matte/track"),
            ("invalid_value", "/tracks/0/clips/1/matte/track"),
            ("invalid_value", "/tracks/0/clips/2/matte/track"),
            ("invalid_value", "/tracks/1/clips/0/matte"),
            ("invalid_value", "/tracks/1/clips/1/adjustment"),
        ],
        "a matte on an audio track is ignored like other picture settings"
    );
    // The range of a number says what to use already.
    assert!(
        (issues.iter().enumerate()).all(|(n, issue)| n == 2 || issue.hint.is_some()),
        "{issues:?}"
    );
    assert_eq!(
        issues[7].message,
        "clip g: its track v2 is the matte of clip f, so it cannot have a matte of its own"
    );
}

#[test]
fn visualizers_find_what_they_hear_and_are_validated() {
    let timeline = check(
        r#"[{"id": "voice", "kind": "audio", "clips": [
                {"id": "late", "asset": "music", "start": 2, "duration": 1},
                {"id": "talk", "asset": "music", "start": 0, "duration": 1}]},
            {"id": "v1", "kind": "video", "clips": [
                {"id": "bars", "visualizer": {}, "start": 0, "duration": 1},
                {"id": "ring", "visualizer": {"kind": "level", "source": {"track": "voice"}},
                 "start": 1, "duration": 1},
                {"id": "wave", "visualizer": {"kind": "waveform", "source": {"clip": "late"}},
                 "start": 2, "duration": 1}]}]"#,
    )
    .unwrap();
    let hears: Vec<crate::Hears> = timeline.tracks[1]
        .clips
        .iter()
        .map(|clip| match &clip.source {
            Source::Visualizer(visualizer) => visualizer.hears,
            _ => unreachable!(),
        })
        .collect();
    // Clips by their place on the track, in time order.
    use crate::Hears;
    assert_eq!(hears, [Hears::Mix, Hears::Track(0), Hears::Clip(0, 1)]);
    let bars = &timeline.tracks[1].clips[0];
    assert!(bars.shows_picture() && !bars.plays_audio() && !bars.is_steady());

    let issues = check(
        r#"[{"id": "voice", "kind": "audio", "clips": [
                {"id": "a", "visualizer": {}, "start": 0, "duration": 1}]},
            {"id": "v1", "kind": "video", "clips": [
                {"id": "b", "visualizer": {"count": 0}, "start": 0, "duration": 1},
                {"id": "c", "visualizer": {"source": {"track": "nowhere"}}, "start": 1, "duration": 1},
                {"id": "d", "visualizer": {"source": {"clip": "nothing"}}, "start": 2, "duration": 1},
                {"id": "e", "visualizer": {"kind": "level", "count": 4, "low": 10}, "start": 3, "duration": 1},
                {"id": "f", "visualizer": {}, "shape": {"size": [1, 1]}, "start": 4, "duration": 1}]}]"#,
    )
    .unwrap_err();
    let found: Vec<(&str, &str)> = issues
        .iter()
        .map(|issue| (issue.code, issue.path.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("missing_stream", "/tracks/0/clips/0/visualizer"),
            ("invalid_value", "/tracks/1/clips/0/visualizer/count"),
            ("invalid_value", "/tracks/1/clips/3/visualizer/count"),
            ("invalid_clip", "/tracks/1/clips/4"),
            ("unknown_track", "/tracks/1/clips/1/visualizer/source/track"),
            ("unknown_clip", "/tracks/1/clips/2/visualizer/source/clip"),
        ]
    );
    assert!(
        issues.iter().all(|issue| issue.hint.is_some()),
        "{issues:?}"
    );
}

#[test]
fn sound_crossings_are_validated_and_placed_in_flicks() {
    let found = codes(check(
        r#"[{"id": "v", "kind": "video", "clips": [
                {"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2},
                {"id": "b", "asset": "a", "start": 2, "in": 0.1, "duration": 2, "audio": {"split": 0.5}},
                {"id": "c", "asset": "a", "start": 4, "in": 5, "duration": 1, "audio": {"crossfade": 3}},
                {"id": "d", "asset": "a", "start": 6, "in": 5, "duration": 1, "audio": {"crossfade": 0.1}},
                {"id": "e", "asset": "a", "start": 7, "in": 1, "duration": 1, "speed": 2, "audio": {"crossfade": 0.1}},
                {"id": "e2", "asset": "a", "start": 8, "in": 1, "duration": 1},
                {"id": "f", "asset": "a", "start": 9, "in": 1, "duration": 1, "fade_in": 0.1, "audio": {"split": -0.2}},
                {"id": "g", "asset": "a", "start": 10, "in": 1, "duration": 0.5, "audio": {"crossfade": -1}}]},
            {"id": "m", "kind": "audio", "audio": {"crossfade": 11}, "clips": []}]"#,
    ));
    assert_eq!(
        found,
        [
            ("crossfade_handles", "/tracks/0/clips/1/audio".to_string()),
            ("crossfade_too_long", "/tracks/0/clips/2/audio".to_string()),
            (
                "crossfade_without_previous",
                "/tracks/0/clips/3/audio".to_string()
            ),
            ("crossfade_speed", "/tracks/0/clips/4/audio".to_string()),
            (
                "crossfade_and_fade",
                "/tracks/0/clips/6/fade_in".to_string()
            ),
            (
                "invalid_value",
                "/tracks/0/clips/7/audio/crossfade".to_string()
            ),
            ("invalid_value", "/tracks/1/audio/crossfade".to_string()),
        ]
    );

    // A J-cut with a crossfade, and the track's crossfade at the other
    // cut, shortened to the source the clip has before its in.
    let timeline = check(
        r#"[{"id": "v", "kind": "video", "audio": {"crossfade": 0.2}, "clips": [
                {"id": "a", "asset": "a", "start": 0, "in": 1, "duration": 2},
                {"id": "b", "asset": "a", "start": 2, "in": 4, "duration": 2, "audio": {"split": 0.5, "crossfade": 0.1, "curve": "s_curve"}},
                {"id": "c", "asset": "a", "start": 4, "in": 0.04, "duration": 2}]}]"#,
    )
    .unwrap();
    let cuts = timeline.tracks[0].audio_cuts(timeline.fps);
    let secs = |time: Time| (time.as_secs_f64() * 1000.0).round() / 1000.0;
    assert!(cuts[0].is_none());
    let j = cuts[1].unwrap();
    assert_eq!(
        (secs(j.start), secs(j.end), j.curve),
        (1.45, 1.55, crate::project::FadeCurve::SCurve)
    );
    let declick = cuts[2].unwrap();
    assert_eq!((secs(declick.start), secs(declick.end)), (3.96, 4.04));
    assert_eq!(declick.curve, crate::project::FadeCurve::Linear);
}

#[test]
fn a_timeline_reads_as_derived_until_it_picks_channels_or_a_mono_output() {
    // The sound key is made of this text: the fields added since keep a
    // project that does not use them on its key. These mirror the
    // fields as they were, with `Debug` derived.
    #[derive(Debug)]
    #[allow(dead_code)]
    struct Timeline<'a> {
        width: &'a u32,
        height: &'a u32,
        fps: &'a crate::FrameRate,
        sample_rate: &'a u32,
        background: &'a [u8; 3],
        background_gradient: &'a Option<project::Gradient>,
        transparent: &'a bool,
        frames: &'a i64,
        tracks: &'a [super::Track],
        limiter: &'a Option<project::Limiter>,
        loudness: &'a Option<f64>,
        compositions: &'a std::collections::BTreeMap<String, super::Timeline>,
        markers: &'a [crate::marker::Placed],
        note: &'a Option<String>,
        metadata: &'a Option<project::Metadata>,
        check_ignore: &'a [String],
        unused_assets: &'a [String],
        unused_styles: &'a [String],
    }
    #[derive(Debug)]
    #[allow(dead_code)]
    struct Media<'a> {
        asset: &'a String,
        path: &'a std::path::PathBuf,
        source_in: &'a Time,
        source_duration: &'a Time,
        picture: &'a Option<(u32, u32)>,
        still: &'a bool,
        turned: &'a (u32, bool),
        rotation_ignored: &'a bool,
        variable_frame_rate: &'a bool,
        alpha: &'a bool,
        alpha_undecodable: &'a bool,
        looped: &'a bool,
        rate: &'a Option<crate::FrameRate>,
        audio: &'a bool,
        has_sound: &'a bool,
        transcript: &'a Option<std::sync::Arc<crate::transcript::Transcript>>,
    }
    let tracks = r#"[{"id": "v", "kind": "video", "clips": [
        {"id": "c", "asset": "a", "start": 0, "duration": 1}]}]"#;
    let timeline = check(tracks).unwrap();
    let t = &timeline;
    let derived = Timeline {
        width: &t.width,
        height: &t.height,
        fps: &t.fps,
        sample_rate: &t.sample_rate,
        background: &t.background,
        background_gradient: &t.background_gradient,
        transparent: &t.transparent,
        frames: &t.frames,
        tracks: &t.tracks,
        limiter: &t.limiter,
        loudness: &t.loudness,
        compositions: &t.compositions,
        markers: &t.markers,
        note: &t.note,
        metadata: &t.metadata,
        check_ignore: &t.check_ignore,
        unused_assets: &t.unused_assets,
        unused_styles: &t.unused_styles,
    };
    assert_eq!(format!("{timeline:?}"), format!("{derived:?}"));
    let m = timeline.tracks[0].clips[0].media().unwrap();
    let derived = Media {
        asset: &m.asset,
        path: &m.path,
        source_in: &m.source_in,
        source_duration: &m.source_duration,
        picture: &m.picture,
        still: &m.still,
        turned: &m.turned,
        rotation_ignored: &m.rotation_ignored,
        variable_frame_rate: &m.variable_frame_rate,
        alpha: &m.alpha,
        alpha_undecodable: &m.alpha_undecodable,
        looped: &m.looped,
        rate: &m.rate,
        audio: &m.audio,
        has_sound: &m.has_sound,
        transcript: &m.transcript,
    };
    assert_eq!(format!("{m:?}"), format!("{derived:?}"));
    // What the source holds is not part of it; what is picked is.
    assert!(m.sound.is_some());
    let mut picked = timeline.clone();
    picked.channels = project::AudioLayout::Mono;
    if let Source::Media(media) = &mut picked.tracks[0].clips[0].source {
        media.stream = Some(1);
        media.pick = Some([1, 0]);
    }
    let text = format!("{picked:?}");
    assert!(text.contains("stream: 1, pick: [1, 0] }"), "{text}");
    assert!(
        text.contains("loudness: None, channels: Mono, compositions"),
        "{text}"
    );
}

#[test]
fn non_uniform_scale_negative_flip_and_anchor_are_validated_and_interpolated() {
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "shape": {"size": [0.5, 0.5]}, "start": 0, "duration": 2,
             "scale": [{"t": 0, "v": 1}, {"t": 1, "v": [2, -0.5]}],
             "anchor": [{"t": 0, "v": [-1, 1]}, {"t": 1, "v": [1, 1]}]},
            {"id": "b", "shape": {"size": [0.5, 0.5]}, "start": 2, "duration": 1,
             "scale": [-1, 1], "anchor": [0, 1]}]}]"#,
    )
    .unwrap();
    let a = &timeline.tracks[0].clips[0];
    let b = &timeline.tracks[0].clips[1];
    assert_eq!(a.pose_at(0.0, (320, 180)).scale, [1.0, 1.0]);
    assert_eq!(a.pose_at(0.5, (320, 180)).scale, [1.5, 0.25]);
    assert_eq!(a.pose_at(1.0, (320, 180)).scale, [2.0, -0.5]);
    assert_eq!(a.pose_at(0.5, (320, 180)).anchor, [0.0, 1.0]);
    assert_eq!(b.pose_at(0.0, (320, 180)).scale, [-1.0, 1.0]);
    assert_eq!(b.pose_at(0.0, (320, 180)).anchor, [0.0, 1.0]);
    assert!(!a.is_steady() && b.is_steady());

    // Zero on either scale axis is refused.
    for bad in [
        r#""scale": 0"#,
        r#""scale": [0, 1]"#,
        r#""scale": [1, 0]"#,
        r#""scale": [{"t": 0, "v": [1, 1]}, {"t": 1, "v": [0, 1]}]"#,
    ] {
        let issues = check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                {{"id": "x", "shape": {{"size": [0.5, 0.5]}}, "start": 0, "duration": 1, {bad}}}]}}]"#
        ))
        .unwrap_err();
        assert_eq!(issues[0].code, "invalid_value", "{bad}: {:?}", issues);
    }
}

#[test]
fn animated_shape_geometry_fill_opacity_and_trim_are_validated() {
    let timeline = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "bar", "shape": {
                "size": [{"t": 0, "v": [0, 0.1]}, {"t": 1, "v": [0.5, 0.1]}],
                "radius": [{"t": 0, "v": 0}, {"t": 1, "v": 0.04}],
                "outline": [{"t": 0, "v": 0.005}, {"t": 1, "v": 0.02}],
                "fill_opacity": [{"t": 0, "v": 0}, {"t": 1, "v": 1}],
                "trim_start": 0, "trim_end": [{"t": 0, "v": 0}, {"t": 1, "v": 1}],
                "trim_offset": [{"t": 0, "v": 0}, {"t": 1, "v": 2}]
            }, "start": 0, "duration": 1},
            {"id": "line", "shape": {
                "kind": "arrow", "points": [[-0.5, 0], [0.5, 0]],
                "width": [{"t": 0, "v": 0.01}, {"t": 1, "v": 0.03}],
                "trim_end": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]
            }, "start": 1, "duration": 1}]}]"#,
    )
    .unwrap();
    assert!(!timeline.tracks[0].clips[0].is_steady());
    assert!(!timeline.tracks[0].clips[1].is_steady());

    // Trim on a closed shape without an outline is refused with a helpful hint.
    let issues = check(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "no_outline", "shape": {"kind": "ellipse", "size": [0.3, 0.3], "trim_end": 0.5},
             "start": 0, "duration": 1}]}]"#,
    )
    .unwrap_err();
    assert_eq!(issues[0].code, "invalid_value");
    assert_eq!(issues[0].path, "/tracks/0/clips/0/shape/trim_end");
    assert!(issues[0].hint.as_deref().unwrap_or("").contains("outline"));

    // Out-of-range trim_end and fill_opacity are refused.
    for bad in [
        r#""outline": 0.01, "trim_end": 1.5"#,
        r#""outline": 0.01, "trim_start": -0.1"#,
        r#""fill_opacity": 1.2"#,
    ] {
        let issues = check(&format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                {{"id": "x", "shape": {{"size": [0.3, 0.3], {bad}}}, "start": 0, "duration": 1}}]}}]"#
        ))
        .unwrap_err();
        assert_eq!(issues[0].code, "invalid_value", "{bad}: {issues:?}");
    }
}

#[test]
fn motion_graphics_report_the_offending_field_and_segment() {
    let result=check(r#"[{"id":"v","kind":"video","clips":[
        {"id":"a1","start":0,"duration":2,"shape":{"kind":"path","size":[1,1],"path":"M0 0 L1 0 L0 1 Z","morph_to":"M0 0 Q1 1 1 0 L0 1 Z","marker_radius":0.1},
         "plane":{"camera":{"near":0,"fov":180}}},
        {"id":"a2","start":2,"duration":2,"text":{"content":"Hello","animate":{"in":"rise","cursor":true}}}
    ]}]"#).unwrap_err();
    for path in [
        "0/shape/morph_to",
        "0/shape/marker_radius",
        "0/plane/camera/fov",
        "0/plane/camera/near",
        "1/text/animate/cursor",
    ] {
        let issue = result
            .iter()
            .find(|issue| issue.path == format!("/tracks/0/clips/{path}"))
            .unwrap_or_else(|| panic!("{path}: {result:?}"));
        if path.ends_with("morph_to") {
            assert!(issue.message.contains("segment 2"));
        }
    }
}
