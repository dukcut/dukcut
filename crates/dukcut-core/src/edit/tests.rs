use super::*;
use crate::beats;

/// Track v1 holds a (0-4), b (4-10) and c (10-12); track m holds song (0-12).
fn project() -> Project {
    Project::parse(
        r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
            "assets": {"x": {"path": "x.mp4"}, "music": {"path": "m.mp3"}},
            "tracks": [
                {"id": "v1", "kind": "video", "clips": [
                    {"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 4},
                    {"id": "b", "asset": "x", "start": 4, "in": 20, "duration": 6},
                    {"id": "c", "asset": "x", "start": 10, "in": 40, "duration": 2}]},
                {"id": "m", "kind": "audio", "clips": [{"id": "song", "asset": "music", "start": 0, "duration": 12}]}
            ]}"#,
    )
    .unwrap()
}

/// Applies `ops`, an array of operations or one.
fn edit(project: &mut Project, ops: &str) -> Result<(), EditError> {
    let ops = match serde_json::from_str::<Value>(ops).unwrap() {
        Value::Array(ops) => Value::Array(ops),
        one => Value::Array(vec![one]),
    };
    let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
    ops.iter().try_for_each(|op| apply(project, op))
}

/// Each clip as `id start in duration`.
fn layout(project: &Project, track: &str) -> Vec<String> {
    let track = project.tracks.iter().find(|t| t.id == track).unwrap();
    track
        .clips
        .iter()
        .map(|c| format!("{} {} {} {}", c.id, c.start, c.source_in, c.duration))
        .collect()
}

#[test]
fn trim_removes_material_and_ripple_closes_the_gap() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "trim", "clip": "b", "head": 1, "tail": 0.5}]"#,
    )
    .unwrap();
    assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 5 21 4.5", "c 10 40 2"]);

    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "trim", "clip": "b", "head": 1, "tail": 0.5, "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 4 21 4.5", "c 8.5 40 2"]);

    let error = edit(&mut p, r#"[{"op": "trim", "clip": "c", "tail": 2}]"#).unwrap_err();
    assert_eq!(error.hint.as_deref(), Some("use remove_clip to delete it"));
}

#[test]
fn cut_removes_a_time_range_from_every_track() {
    let mut p = project();
    // Takes the end of a, all of b's first second, and splits song.
    edit(&mut p, r#"[{"op": "cut", "start": 3, "end": 5}]"#).unwrap();
    assert_eq!(layout(&p, "v1"), ["a 0 10 3", "b 3 21 5", "c 8 40 2"]);
    assert_eq!(layout(&p, "m"), ["song 0 0 3", "song_2 3 5 7"]);

    let mut p = project();
    edit(&mut p, r#"[{"op": "cut", "start": 4, "end": 10}]"#).unwrap();
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 4", "c 4 40 2"],
        "a clip inside the range disappears"
    );
}

#[test]
fn cut_ranges_cuts_each_range_where_it_was() {
    // In any order, two of them overlapping: 1-2, 3-5 (from 3-4 and
    // 3.5-5), and 11-11.5, each in times from before the edit.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "cut_ranges", "ranges": [[11, 11.5], [3, 4], [1, 2], [3.5, 5]]}]"#,
    )
    .unwrap();
    let mut q = project();
    edit(
        &mut q,
        r#"[{"op": "cut", "start": 11, "end": 11.5}, {"op": "cut", "start": 3, "end": 5}, {"op": "cut", "start": 1, "end": 2}]"#,
    )
    .unwrap();
    // The same pieces, but named in timeline order.
    assert_eq!(p.tracks[0], q.tracks[0]);
    assert_eq!(layout(&q, "m")[1], "song_4 1 2 1");
    assert_eq!(
        layout(&p, "m"),
        [
            "song 0 0 1",
            "song_2 1 2 1",
            "song_3 2 5 6",
            "song_4 8 11.5 0.5"
        ]
    );
    assert_eq!(
        layout(&p, "v1"),
        [
            "a 0 10 1",
            "a_2 1 12 1",
            "b 2 21 5",
            "c 7 40 1",
            "c_2 8 41.5 0.5"
        ]
    );
    assert_eq!(p.tracks[1].clips.last().unwrap().end(), 8.5);

    for ranges in ["[]", "[[2, 1]]", "[[-1, 1]]"] {
        let ops = format!(r#"[{{"op": "cut_ranges", "ranges": {ranges}}}]"#);
        assert!(edit(&mut project(), &ops).is_err(), "{ranges}");
    }
}

#[test]
fn cut_ranges_names_the_pieces_in_timeline_order() {
    let mut p = project();
    // An id that is taken already is skipped, and never changes.
    let mut taken = p.tracks[0].clips[2].clone();
    taken.id = "b_3".into();
    taken.start = 20.0;
    p.tracks[0].clips.push(taken);
    // b plays source 20-26 at 4-10: a marker in a cut range, and one in
    // each of its last two pieces.
    p.tracks[0].clips[1].markers = serde_json::from_str(
        r#"[{"id": "gone", "at": 22.2}, {"id": "early", "at": 22.7}, {"id": "late", "at": 24.0}]"#,
    )
    .unwrap();
    edit(
        &mut p,
        r#"[{"op": "cut_ranges", "ranges": [[5, 5.5], [6, 6.5], [7, 7.5]]}]"#,
    )
    .unwrap();
    assert_eq!(
        layout(&p, "v1"),
        [
            "a 0 10 4",
            "b 4 20 1",
            "b_2 5 21.5 0.5",
            "b_4 5.5 22.5 0.5",
            "b_5 6 23.5 2.5",
            "c 8.5 40 2",
            "b_3 18.5 40 2"
        ]
    );
    assert_eq!(holder(&p, "gone"), "b_2", "trimmed away at the end of b_2");
    assert_eq!(holder(&p, "early"), "b_4");
    assert_eq!(holder(&p, "late"), "b_5");
    // The song under them is cut into pieces too, also in order.
    let song: Vec<String> = layout(&p, "m")
        .iter()
        .map(|line| line.split(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(song, ["song", "song_2", "song_3", "song_4"]);
}

#[test]
fn assets_take_a_transcript() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_asset", "id": "talk", "path": "talk.mp4", "transcript": "talk.mp4.transcript.json"},
            {"op": "set_asset", "id": "x", "fields": {"transcript": "x.json"}}]"#,
    )
    .unwrap();
    assert_eq!(
        p.assets["talk"].transcript.as_deref(),
        Some("talk.mp4.transcript.json")
    );
    assert_eq!(p.assets["x"].transcript.as_deref(), Some("x.json"));
    edit(
        &mut p,
        r#"[{"op": "set_asset", "id": "x", "fields": {"transcript": null}}]"#,
    )
    .unwrap();
    assert_eq!(p.assets["x"].transcript, None);
    assert!(
        edit(
            &mut p,
            r#"[{"op": "set_asset", "id": "nope", "fields": {}}]"#
        )
        .is_err()
    );
    assert!(
        edit(
            &mut p,
            r#"[{"op": "set_asset", "id": "x", "fields": {"id": "y"}}]"#
        )
        .is_err()
    );
    assert!(
        edit(
            &mut p,
            r#"[{"op": "set_asset", "id": "x", "fields": {"speakers": 2}}]"#
        )
        .is_err()
    );
}

#[test]
fn split_remove_move_and_set() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "split", "clip": "b", "at": 6},
            {"op": "remove_clip", "clip": "a", "ripple": true},
            {"op": "add_track", "id": "v2", "kind": "video"},
            {"op": "move_clip", "clip": "c", "track": "v2", "start": 1},
            {"op": "set", "clip": "c", "fields": {"opacity": 0.5, "in": null}},
            {"op": "add_clip", "track": "v2", "clip": {"asset": "x", "start": 5, "duration": 1}}]"#,
    )
    .unwrap();
    assert_eq!(layout(&p, "v1"), ["b 0 20 2", "b_2 2 22 4"]);
    assert_eq!(layout(&p, "v2"), ["c 1 0 2", "c5 5 0 1"]);
    assert_eq!(
        p.clip_mut("c").unwrap().opacity,
        crate::project::Animated::Fixed(0.5)
    );
    assert_eq!(
        layout(&p, "m"),
        ["song 0 0 12"],
        "a clip that starts before the removed one stays put"
    );
}

#[test]
fn splitting_keeps_fades_on_the_outer_edges_and_animations_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"fade_in": 1, "fade_out": 1,
                "opacity": [{"t": 0, "v": 0}, {"t": 6, "v": 1}]}},
            {"op": "split", "clip": "b", "at": 6}]"#,
    )
    .unwrap();
    let (first, second) = (
        p.clip_mut("b").unwrap().clone(),
        p.clip_mut("b_2").unwrap().clone(),
    );
    assert_eq!((first.fade_in, first.fade_out), (1.0, 0.0));
    assert_eq!((second.fade_in, second.fade_out), (0.0, 1.0));
    // Two seconds into the original clip is the start of the second half.
    assert_eq!(first.opacity.at(2.0), second.opacity.at(0.0));
    assert_eq!(second.opacity.at(4.0), Some(1.0));
}

#[test]
fn splitting_inside_any_ease_keeps_every_value() {
    for ease in [
        r#""out_back""#,
        r#""in_out_elastic""#,
        r#""out_bounce""#,
        "[0.68, -0.6, 0.32, 1.6]",
        r#"{"kind": "spring", "bounce": 0.5}"#,
        r#"{"kind": "steps", "count": 4}"#,
    ] {
        let mut p = project();
        edit(
            &mut p,
            &format!(
                r#"[{{"op": "set", "clip": "b", "fields": {{
                    "position": [{{"t": 0.5, "v": [0, 0], "ease": {ease}}}, {{"t": 5, "v": [1, -0.5]}}]}}}},
                    {{"op": "split", "clip": "b", "at": 6.25}},
                    {{"op": "trim", "clip": "b_2", "head": 0.5}}]"#
            ),
        )
        .unwrap();
        let whole = project();
        let mut whole = whole.clips().find(|(_, c)| c.id == "b").unwrap().1.clone();
        edit_clip(&mut whole, ease);
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        // The keys stay where they were on the timeline, each half
        // reading them on its own clock: 2.25 s and 2.75 s in.
        for n in 0..=60 {
            let t = n as f64 * 0.1;
            let original = whole.position.at(t).unwrap();
            let half = match t < 2.25 {
                true => first.position.at(t).unwrap(),
                false => second.position.at(t - 2.75).unwrap(),
            };
            for i in 0..2 {
                assert!((half[i] - original[i]).abs() < 1e-12, "{ease} at {t}");
            }
        }
    }

    // A ramp that does not overshoot plays the same source either way.
    for ease in [
        r#""in_out_quint""#,
        "[0.2, 0.8, 0.2, 1]",
        r#"{"kind": "spring", "bounce": 0}"#,
        r#""out_bounce""#,
    ] {
        let mut p = project();
        edit(
            &mut p,
            &format!(
                r#"[{{"op": "set", "clip": "b", "fields": {{
                    "speed": [{{"t": 0, "v": 0.5, "ease": {ease}}}, {{"t": 6, "v": 2}}]}}}},
                    {{"op": "split", "clip": "b", "at": 7}}]"#
            ),
        )
        .unwrap();
        let (first, second) = (
            p.clip_mut("b").unwrap().clone(),
            p.clip_mut("b_2").unwrap().clone(),
        );
        let mut whole = first.clone();
        whole.duration = 6.0;
        assert!(
            (second.source_in - (20.0 + whole.source_seconds(3.0))).abs() < 1e-6,
            "{ease}"
        );
        for t in [0.5, 1.5, 2.9] {
            let along = second.source_in + second.source_seconds(t);
            assert!(
                (along - (20.0 + whole.source_seconds(3.0 + t))).abs() < 1e-6,
                "{ease}"
            );
        }
    }
}

/// Gives clip `b` of [`project`] the position animation of the test above.
fn edit_clip(clip: &mut Clip, ease: &str) {
    clip.position = serde_json::from_str(&format!(
        r#"[{{"t": 0.5, "v": [0, 0], "ease": {ease}}}, {{"t": 5, "v": [1, -0.5]}}]"#
    ))
    .unwrap();
}

/// A caption of four words, a second each, from 1 s.
fn caption() -> Project {
    Project::parse(
        r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
            "tracks": [{"id": "subs", "kind": "video", "clips": [
                {"id": "t", "start": 1, "duration": 4, "text": {"content": "one two,\nthree four",
                 "words": [{"text": "one", "start": 0, "end": 1}, {"text": "two", "start": 1, "end": 2},
                           {"text": "three", "start": 2, "end": 3}, {"text": "four", "start": 3, "end": 4}],
                 "karaoke": {}}}]}]}"#,
    )
    .unwrap()
}

/// `text start-end` of each word of a clip's text, and its content.
fn said(project: &mut Project, clip: &str) -> (String, Vec<String>) {
    let text = project.clip_mut(clip).unwrap().text.clone().unwrap();
    let words = text
        .words
        .iter()
        .map(|w| format!("{} {}-{}", w.text, w.start.unwrap(), w.end.unwrap()))
        .collect();
    (text.content, words)
}

#[test]
fn splitting_and_trimming_a_caption_keep_its_words_in_place() {
    // A cut in the middle of `two` (1–2 s of the clip): it has more of
    // itself before, so it stays with the first half.
    let mut p = caption();
    edit(&mut p, r#"[{"op": "split", "clip": "t", "at": 2.6}]"#).unwrap();
    assert_eq!(
        said(&mut p, "t"),
        ("one two,".into(), vec!["one 0-1".into(), "two 1-2".into()])
    );
    assert_eq!(
        said(&mut p, "t_2"),
        (
            "three four".into(),
            vec!["three 0.4-1.4".into(), "four 1.4-2.4".into()]
        )
    );
    assert!(crate::resolve(&p, std::path::Path::new("."), &mut |_| unreachable!()).is_ok());

    // Trimming the head shifts the words like keyframes and drops the
    // one no longer said.
    let mut p = caption();
    edit(
        &mut p,
        r#"[{"op": "trim", "clip": "t", "head": 0.6, "tail": 0.6}]"#,
    )
    .unwrap();
    assert_eq!(
        said(&mut p, "t"),
        (
            "two,\nthree".into(),
            vec!["two 0.4-1.4".into(), "three 1.4-2.4".into()]
        )
    );
    // A word cut through stays when most of it is kept, and may end
    // after the clip.
    let mut p = caption();
    edit(&mut p, r#"[{"op": "trim", "clip": "t", "tail": 0.4}]"#).unwrap();
    assert_eq!(said(&mut p, "t").1.last().unwrap(), "four 3-4");
    assert!(crate::resolve(&p, std::path::Path::new("."), &mut |_| unreachable!()).is_ok());

    // Without any of its words a half would show nothing.
    let mut p = caption();
    let error = edit(&mut p, r#"[{"op": "split", "clip": "t", "at": 1.3}]"#).unwrap_err();
    assert!(
        error.message.contains("without any of the words"),
        "{}",
        error.message
    );

    // Words written without content keep no content.
    let mut p = caption();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "t", "fields": {"text": {"words": [{"text": "a", "start": 0, "end": 2}, {"text": "b", "start": 2, "end": 4}], "karaoke": {}}}},
            {"op": "split", "clip": "t", "at": 3}]"#,
    )
    .unwrap();
    assert_eq!(said(&mut p, "t"), (String::new(), vec!["a 0-2".into()]));
    assert_eq!(said(&mut p, "t_2"), (String::new(), vec!["b 0-2".into()]));

    // A cut removes the captions it leaves without words.
    let mut p = caption();
    edit(
        &mut p,
        r#"[{"op": "add_clip", "track": "subs", "clip": {"id": "u", "start": 6, "duration": 1,
              "text": {"words": [{"text": "gone", "start": 0, "end": 0.4}], "karaoke": {}}}},
            {"op": "cut", "start": 5.9, "end": 6.5}]"#,
    )
    .unwrap();
    assert!(p.clip_mut("u").is_none());
    assert_eq!(said(&mut p, "t").1.len(), 4);
}

#[test]
fn text_without_words_is_described_as_it_always_was() {
    // Render cache keys are made of this.
    let text: crate::project::Text =
        serde_json::from_str(r#"{"content": "Hi", "highlight": "Hi"}"#).unwrap();
    assert_eq!(
        format!("{text:?}"),
        r#"Text { content: "Hi", size: 0.06, color: Fixed(Color([255, 255, 255])), font: None, align: Center, max_width: 0.9, background: None, background_opacity: 0.6, outline: 0.0, outline_color: Color([0, 0, 0]), highlight: Some("Hi"), highlight_color: Color([255, 212, 0]), line_height: None }"#
    );
    assert_eq!(
        serde_json::to_string(&text).unwrap(),
        r#"{"content":"Hi","highlight":"Hi"}"#
    );
}

#[test]
fn tracks_and_output_take_mixing_settings() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set_track", "track": "m", "fields": {"duck": {"under": ["v1"], "amount_db": -9}}},
            {"op": "set_output", "fields": {"loudness": -14, "limiter": {"ceiling_db": -2}}}]"#,
    )
    .unwrap();
    let duck = p.tracks[1].duck.clone().unwrap();
    assert_eq!((duck.under, duck.amount_db), (vec!["v1".to_string()], -9.0));
    assert_eq!(p.output.loudness, Some(-14.0));
    assert_eq!(p.output.limiter.as_ref().unwrap().ceiling_db, -2.0);
    assert!(p.to_json().contains(r#""duck": {"#));

    edit(
        &mut p,
        r#"[{"op": "set_output", "fields": {"loudness": null, "limiter": null}}]"#,
    )
    .unwrap();
    assert_eq!((p.output.loudness, p.output.limiter.clone()), (None, None));
    // A removed track stops being something to duck under.
    edit(&mut p, r#"[{"op": "remove_track", "id": "v1"}]"#).unwrap();
    assert_eq!(p.tracks[0].duck, None);

    let error = edit(
        &mut p,
        r#"[{"op": "set_track", "track": "m", "fields": {"id": "x"}}]"#,
    )
    .unwrap_err();
    assert_eq!(error.message, "a track's id cannot be set this way");
    let error = edit(
        &mut p,
        r#"[{"op": "set_track", "track": "m", "fields": {"duck": {"under": ["m"], "amout_db": 1}}}]"#,
    )
    .unwrap_err();
    assert!(
        error.message.contains("unknown field `amout_db`"),
        "{}",
        error.message
    );
}

#[test]
fn trimming_and_splitting_keep_a_turn_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"rotation": [{"t": 0, "v": 0}, {"t": 6, "v": 90}],
                "shadow": {"blur": 0.02}}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 6}]"#,
    )
    .unwrap();
    let (first, second) = (
        p.clip_mut("b").unwrap().clone(),
        p.clip_mut("b_2").unwrap().clone(),
    );
    // b started at 4 with 0°; after the trim it starts at 5, 15° in.
    assert_eq!(first.rotation.at(0.0), Some(15.0));
    assert_eq!(second.rotation.at(0.0), Some(30.0));
    assert_eq!(second.shadow, first.shadow, "both halves keep the shadow");

    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"rotation": null, "shadow": null}}]"#,
    )
    .unwrap();
    let reset = p.clip_mut("b").unwrap();
    assert_eq!(
        (&reset.rotation, &reset.shadow),
        (&crate::project::Animated::Fixed(0.0), &None)
    );
}

#[test]
fn edits_keep_the_keys_of_every_effect_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"effects": {
                "rgb_split": {"amount": [{"t": 0, "v": 0.03}, {"t": 6, "v": 0}]},
                "zoom_blur": {"center": [{"t": 0, "v": [0, 0]}, {"t": 6, "v": [0.6, 0]}]},
                "lens": [{"t": 0, "v": 0}, {"t": 6, "v": 0.6}]}}},
            {"op": "split", "clip": "b", "at": 6}]"#,
    )
    .unwrap();
    // b starts at 4, so the second half starts two seconds into it.
    let second = p.clip_mut("b_2").unwrap().clone();
    let effects = &second.effects;
    let split = effects.rgb_split.as_ref().unwrap();
    let near = |found: Option<f64>, want: f64| (found.unwrap() - want).abs() < 1e-9;
    assert!(near(split.amount.at(0.0), 0.02));
    assert!(near(effects.lens.at(0.0), 0.2));
    let center = effects.zoom_blur.as_ref().unwrap().center.at(0.0).unwrap();
    assert!((center[0] - 0.2).abs() < 1e-9, "{center:?}");
}

#[test]
fn trimming_keeps_an_animated_shutter_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"motion_blur": {"shutter": [{"t": 0, "v": 0}, {"t": 2, "v": 1}]}}}]"#,
    )
    .unwrap();
    let whole = p.clip_mut("b").unwrap().motion_blur.clone().unwrap();
    edit(&mut p, r#"[{"op": "trim", "clip": "b", "head": 1}]"#).unwrap();
    let trimmed = p.clip_mut("b").unwrap().motion_blur.clone().unwrap();
    for n in 0..30 {
        let t = n as f64 / 30.0;
        assert!((trimmed.shutter_at(t) - whole.shutter_at(t + 1.0)).abs() < 1e-12);
    }
}

#[test]
fn trimming_splitting_and_cutting_keep_a_shake_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"shake": {"amount": [{"t": 0, "v": 0.04}, {"t": 6, "v": 0}],
                "rotation": 2, "seed": 5}}}]"#,
    )
    .unwrap();
    let whole = p.clip_mut("b").unwrap().shake.clone().unwrap();
    // b starts at 4: after the trim at 5, split at 7 and a cut of 8..8.5,
    // the pieces start 1, 3 and 4.5 seconds into the clip as it was.
    edit(
        &mut p,
        r#"[{"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 7},
            {"op": "cut", "start": 8, "end": 8.5}]"#,
    )
    .unwrap();
    for (id, into) in [("b", 1.0), ("b_2", 3.0), ("b_2_2", 4.5)] {
        let shake = p.clip_mut(id).unwrap().shake.clone().unwrap();
        assert_eq!(shake.phase, into, "{id}");
        for n in 0..30 {
            let t = n as f64 / 30.0;
            let (a, b) = (shake.at(t), whole.at(t + into));
            let off = (a.offset[0] - b.offset[0]).abs() + (a.rotation - b.rotation).abs();
            assert!(off < 1e-12, "{id} frame {n}: {a:?} {b:?}");
        }
    }
    // Moving a clip takes its shake along.
    let before = p.clip_mut("b_2").unwrap().shake.clone();
    edit(
        &mut p,
        r#"[{"op": "move_clip", "clip": "b_2", "start": 20}]"#,
    )
    .unwrap();
    assert_eq!(p.clip_mut("b_2").unwrap().shake, before);
}

#[test]
fn edits_keep_grade_and_effect_animations_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {
                "grade": {"saturation": [{"t": 0, "v": 1}, {"t": 6, "v": 0}], "brightness": 0.1},
                "effects": {"blur": [{"t": 0, "v": 0.06}, {"t": 6, "v": 0}]}}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 6}]"#,
    )
    .unwrap();
    let (first, second) = (
        p.clip_mut("b").unwrap().clone(),
        p.clip_mut("b_2").unwrap().clone(),
    );
    // b started at 4; after the trim it starts at 5, a sixth of the way.
    assert_eq!(first.grade.saturation.at(0.0), Some(1.0 - 1.0 / 6.0));
    assert_eq!(second.grade.saturation.at(0.0), Some(1.0 - 2.0 / 6.0));
    assert_eq!(second.effects.blur.at(0.0), Some(0.06 * 4.0 / 6.0));
    assert_eq!(second.grade.brightness, first.grade.brightness);

    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"grade": null, "effects": null}}]"#,
    )
    .unwrap();
    let reset = p.clip_mut("b").unwrap();
    assert!(reset.grade.is_neutral() && reset.effects.is_neutral());
    let text = p.to_json();
    assert!(
        text.contains("\"saturation\"") && text.matches("\"grade\"").count() == 1,
        "{text}"
    );
}

#[test]
fn edits_keep_keys_in_place_and_groups_refuse_what_blends() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {
                "chroma_key": {"tolerance": [{"t": 0, "v": 0.1}, {"t": 6, "v": 0.4}], "spill": 1},
                "blend": "screen"}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 6}]"#,
    )
    .unwrap();
    let (first, second) = (
        p.clip_mut("b").unwrap().clone(),
        p.clip_mut("b_2").unwrap().clone(),
    );
    let key = |clip: &Clip| clip.chroma_key.clone().unwrap();
    assert!((key(&first).tolerance.at(0.0).unwrap() - 0.15).abs() < 1e-9);
    assert!((key(&second).tolerance.at(0.0).unwrap() - 0.2).abs() < 1e-9);
    assert_eq!(key(&second).spill, key(&first).spill);
    assert_eq!(second.blend, crate::project::BlendMode::Screen);

    // A clip that blends, or an adjustment, would see only the group.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_track", "id": "v2", "kind": "video"},
            {"op": "add_clip", "track": "v2", "clip": {"id": "look", "adjustment": {}, "start": 0, "duration": 2}}]"#,
    )
    .unwrap();
    for ops in [
        r#"[{"op": "group", "clips": ["a", "look"], "composition": "g"}]"#,
        r#"[{"op": "set", "clip": "a", "fields": {"blend": "multiply"}},
            {"op": "group", "clips": ["a"], "composition": "g"}]"#,
    ] {
        let error = edit(&mut p.clone(), ops).unwrap_err();
        assert!(
            error
                .message
                .contains("in a group it would only see the group's own clips")
                && error.hint.is_some(),
            "{error:?}"
        );
    }
    edit(
        &mut p,
        r#"[{"op": "group", "clips": ["a", "b"], "composition": "g"}]"#,
    )
    .unwrap();
}

#[test]
fn edits_move_in_by_the_source_a_sped_clip_plays() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": 2, "opacity": [{"t": 0, "v": 0}, {"t": 6, "v": 1}]}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 7}]"#,
    )
    .unwrap();
    // Trimming 1 s of timeline skips 2 s of source; the first half then
    // plays 2 s of timeline, 4 s of source.
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 4", "b 5 22 2", "b_2 7 26 3", "c 10 40 2"]
    );
    // Keyframes are in timeline seconds and stay where they were.
    assert_eq!(p.clip_mut("b").unwrap().opacity.at(0.0), Some(1.0 / 6.0));
    assert_eq!(p.clip_mut("b_2").unwrap().opacity.at(0.0), Some(0.5));

    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": 0.5}}, {"op": "cut", "start": 5, "end": 6}]"#,
    )
    .unwrap();
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 4", "b 4 20 1", "b_2 5 21 4", "c 9 40 2"]
    );

    // Along a ramp from 1× to 3× over 2 s, the first second plays 1.5 s
    // of source, and the ramp stays where it was on the timeline.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": [{"t": 0, "v": 1}, {"t": 2, "v": 3}]}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 7}]"#,
    )
    .unwrap();
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 4", "b 5 21.5 2", "b_2 7 27 3", "c 10 40 2"]
    );
    assert_eq!(p.clip_mut("b").unwrap().speed.at(0.0), Some(2.0));
    assert_eq!(p.clip_mut("b_2").unwrap().speed.at(0.0), Some(3.0));
    let error = edit(&mut p, r#"[{"op": "trim", "clip": "b", "head": -25}]"#).unwrap_err();
    // The 21.5 s before its in: 1 s back down the ramp, then 20 s at 1×.
    assert_eq!(error.hint.as_deref(), Some("use head of at least -21.000"));

    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "a", "fields": {"speed": 4}}]"#,
    )
    .unwrap();
    let error = edit(&mut p, r#"[{"op": "trim", "clip": "a", "head": -3}]"#).unwrap_err();
    assert_eq!(error.hint.as_deref(), Some("use head of at least -2.500"));
    // A freeze frame has as much source before it as anyone wants.
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "a", "fields": {"speed": 0}}, {"op": "trim", "clip": "a", "head": 1, "tail": -5}]"#,
    )
    .unwrap();
    assert_eq!(layout(&p, "v1")[0], "a 1 10 8");
}

#[test]
fn edits_of_a_reversed_clip_keep_its_frames_where_they_were() {
    // b plays 20 to 26 s of x backwards: it ends on its in.
    let reversed = |ops: &str| {
        let mut p = project();
        edit(
            &mut p,
            r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}}]"#,
        )
        .unwrap();
        edit(&mut p, ops).map(|()| layout(&p, "v1")[1..].to_vec())
    };
    // Its head plays the top of the stretch, so trimming it keeps in;
    // its tail plays the bottom, so trimming that moves in.
    assert_eq!(
        reversed(r#"[{"op": "trim", "clip": "b", "head": 1}]"#).unwrap(),
        ["b 5 20 5", "c 10 40 2"]
    );
    assert_eq!(
        reversed(r#"[{"op": "trim", "clip": "b", "tail": 1}]"#).unwrap(),
        ["b 4 21 5", "c 10 40 2"]
    );
    // The first half plays 26 down to 23 s, the second 23 down to 20 s.
    assert_eq!(
        reversed(r#"[{"op": "split", "clip": "b", "at": 7}]"#).unwrap(),
        ["b 4 23 3", "b_2 7 20 3", "c 10 40 2"]
    );
    assert_eq!(
        reversed(r#"[{"op": "cut", "start": 5, "end": 6}]"#).unwrap(),
        ["b 4 25 1", "b_2 5 20 4", "c 9 40 2"]
    );
    assert_eq!(
        reversed(
            r#"[{"op": "set", "clip": "b", "fields": {"speed": -2}}, {"op": "split", "clip": "b", "at": 7}]"#
        )
        .unwrap(),
        ["b 4 26 3", "b_2 7 20 3", "c 10 40 2"]
    );
    // Lengthening its tail reads below in, which has 20 s.
    let error = reversed(r#"[{"op": "trim", "clip": "b", "tail": -21}]"#).unwrap_err();
    assert_eq!(
        error.message,
        "clip b plays backwards and has only 20.000s of source after its end"
    );
    assert_eq!(error.hint.as_deref(), Some("use tail of at least -20.000"));

    // Along a ramp from 1× to 3× backwards over 2 s, 16 s of source,
    // 20 to 36 s. Without its first second, it plays from 34.5 s; the
    // half from 5 to 7 s on the timeline plays down to 29 s.
    let ramp = reversed(
        r#"[{"op": "set", "clip": "b", "fields": {"speed": [{"t": 0, "v": -1}, {"t": 2, "v": -3}]}},
            {"op": "trim", "clip": "b", "head": 1},
            {"op": "split", "clip": "b", "at": 7}]"#,
    )
    .unwrap();
    assert_eq!(ramp, ["b 5 29 2", "b_2 7 20 3", "c 10 40 2"]);
}

/// The project with dissolves into b and c, after `ops`; each clip of
/// v1 as `id start` and whether it still has its transition.
fn with_transitions(ops: &str) -> Vec<String> {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"transition": {"kind": "dissolve", "duration": 0.5}}},
            {"op": "set", "clip": "c", "fields": {"transition": {"kind": "wipe", "duration": 0.5}}}]"#,
    )
    .unwrap();
    edit(&mut p, ops).unwrap();
    let track = p.tracks.iter().find(|t| t.id == "v1").unwrap();
    track
        .clips
        .iter()
        .map(|c| {
            let kind = c.transition.as_ref().map_or("-", |t| t.name());
            format!("{} {} {kind}", c.id, c.start)
        })
        .collect()
}

#[test]
fn edits_keep_a_transition_only_while_a_clip_ends_where_its_clip_starts() {
    assert_eq!(
        with_transitions("[]"),
        ["a 0 -", "b 4 dissolve", "c 10 wipe"]
    );
    // Nothing left to come in from.
    assert_eq!(
        with_transitions(r#"[{"op": "remove_clip", "clip": "a"}]"#),
        ["b 4 -", "c 10 wipe"]
    );
    // Closing the gap makes a the clip c comes in from.
    assert_eq!(
        with_transitions(r#"[{"op": "remove_clip", "clip": "b", "ripple": true}]"#),
        ["a 0 -", "c 4 wipe"]
    );
    assert_eq!(
        with_transitions(r#"[{"op": "move_clip", "clip": "b", "start": 4.5}]"#),
        ["a 0 -", "b 4.5 -", "c 10 -"]
    );
    // Trimming a head without ripple opens a gap; with ripple it does not.
    assert_eq!(
        with_transitions(r#"[{"op": "trim", "clip": "b", "head": 1}]"#),
        ["a 0 -", "b 5 -", "c 10 wipe"]
    );
    assert_eq!(
        with_transitions(r#"[{"op": "trim", "clip": "b", "head": 1, "ripple": true}]"#),
        ["a 0 -", "b 4 dissolve", "c 9 wipe"]
    );
    assert_eq!(
        with_transitions(r#"[{"op": "trim", "clip": "a", "tail": 1, "ripple": true}]"#),
        ["a 0 -", "b 3 dissolve", "c 9 wipe"]
    );
    // The first half of a split keeps the way in; the halves meet in a cut.
    assert_eq!(
        with_transitions(r#"[{"op": "split", "clip": "b", "at": 7}]"#),
        ["a 0 -", "b 4 dissolve", "b_2 7 -", "c 10 wipe"]
    );
    // A cut across a transition leaves both sides meeting, with it.
    assert_eq!(
        with_transitions(r#"[{"op": "cut", "start": 3, "end": 5}]"#),
        ["a 0 -", "b 3 dissolve", "c 8 wipe"]
    );
    // A cut that takes all of b joins a to c.
    assert_eq!(
        with_transitions(r#"[{"op": "cut", "start": 4, "end": 10}]"#),
        ["a 0 -", "c 4 wipe"]
    );
    // Moved to another track, the transitions on both sides go.
    assert_eq!(
        with_transitions(
            r#"[{"op": "add_track", "id": "v2", "kind": "video"}, {"op": "move_clip", "clip": "b", "track": "v2"}]"#
        ),
        ["a 0 -", "c 10 -"]
    );
}

#[test]
fn edits_keep_and_drop_montage_transitions_like_any_other() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"transition": {"kind": "whip", "duration": 0.3, "direction": "up"}}},
            {"op": "set", "clip": "c", "fields": {"transition": {"kind": "spin", "duration": 0.3, "angle": -90}}}]"#,
    )
    .unwrap();
    let kinds = |p: &Project| -> Vec<String> {
        let track = p.tracks.iter().find(|t| t.id == "v1").unwrap();
        track
            .clips
            .iter()
            .map(|c| {
                format!(
                    "{} {}",
                    c.id,
                    c.transition.as_ref().map_or("-", |t| t.name())
                )
            })
            .collect()
    };
    assert_eq!(kinds(&p), ["a -", "b whip", "c spin"]);
    let mut rippled = p.clone();
    edit(
        &mut rippled,
        r#"[{"op": "trim", "clip": "b", "head": 1, "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(kinds(&rippled), ["a -", "b whip", "c spin"]);
    // Its fields stay as they were.
    let track = rippled.tracks.iter().find(|t| t.id == "v1").unwrap();
    let c = track.clips.iter().find(|c| c.id == "c").unwrap();
    assert_eq!(
        c.transition,
        Some(crate::project::Transition::Spin {
            duration: 0.3,
            angle: -90.0,
            shutter: 1.5
        })
    );
    edit(
        &mut p,
        r#"[{"op": "move_clip", "clip": "b", "start": 4.5}]"#,
    )
    .unwrap();
    assert_eq!(kinds(&p), ["a -", "b -", "c -"]);
}

/// The project with a title over a: a band (1-3) on v2 and words (1.5-3) on v3.
fn titled() -> Project {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_track", "id": "v2", "kind": "video"},
            {"op": "add_track", "id": "v3", "kind": "video"},
            {"op": "add_clip", "track": "v2", "clip": {"id": "band", "shape": {"size": [1, 0.2]}, "start": 1, "duration": 2}},
            {"op": "add_clip", "track": "v2", "clip": {"id": "later", "shape": {"size": [1, 0.2]}, "start": 8, "duration": 1}},
            {"op": "add_clip", "track": "v3", "clip": {"id": "words", "text": {"content": "Hi"}, "start": 1.5, "duration": 1.5,
                "opacity": [{"t": 0, "v": 0}, {"t": 1, "v": 1}]}}]"#,
    )
    .unwrap();
    p
}

#[test]
fn grouping_moves_clips_into_a_composition_that_one_clip_plays() {
    let mut p = titled();
    edit(
        &mut p,
        r#"[{"op": "group", "clips": ["band", "words"], "composition": "title"}]"#,
    )
    .unwrap();
    // The group starts where its first clip did and its clips keep
    // their order, each on a track named after the one it was on.
    let title = &p.compositions["title"];
    let inside: Vec<String> = title
        .tracks
        .iter()
        .flat_map(|track| {
            track
                .clips
                .iter()
                .map(move |c| format!("{} {} {} {}", track.id, c.id, c.start, c.duration))
        })
        .collect();
    assert_eq!(inside, ["title_v2 band 0 2", "title_v3 words 0.5 1.5"]);
    assert_eq!(layout(&p, "v2"), ["later 8 0 1"]);
    assert_eq!(
        layout(&p, "v3"),
        ["title 1 0 2"],
        "on the topmost of their tracks"
    );
    assert_eq!(
        p.clip_mut("title").unwrap().composition.as_deref(),
        Some("title")
    );
    // Animations are in each clip's own time and stay as they were.
    assert_eq!(p.clip_mut("words").unwrap().opacity.at(0.5), Some(0.5));

    // Clips inside are edited by id; a ripple stays inside the composition.
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "words", "fields": {"scale": 2}},
            {"op": "add_track", "id": "title_top", "kind": "video", "composition": "title"},
            {"op": "add_clip", "track": "title_v2", "clip": {"id": "tail", "shape": {"size": [1, 1]}, "start": 2, "duration": 1}},
            {"op": "trim", "clip": "band", "tail": 0.5, "ripple": true},
            {"op": "set_composition", "composition": "title", "fields": {"params": {"name": "Name"}}},
            {"op": "set", "clip": "title", "fields": {"params": {"name": "Ana"}, "opacity": 0.5}}]"#,
    )
    .unwrap();
    let title = &p.compositions["title"];
    assert_eq!(title.tracks.len(), 3);
    assert_eq!(title.tracks[0].clips[1].start, 1.5, "tail follows band");
    assert_eq!(layout(&p, "v1")[2], "c 10 40 2", "the project's clips stay");
    assert_eq!(title.params["name"], "Name");
    let text = p.to_json();
    assert_eq!(Project::parse(&text).unwrap(), p);
    assert!(text.contains(r#""composition": "title""#), "{text}");

    let error = edit(&mut p, r#"[{"op": "remove_composition", "id": "title"}]"#).unwrap_err();
    assert_eq!(error.message, "composition \"title\" is played by title");
    let error = edit(
        &mut p,
        r#"[{"op": "group", "clips": ["a", "band"], "composition": "mixed"}]"#,
    )
    .unwrap_err();
    assert_eq!(
        error.message,
        "clips a and band are not on the same timeline"
    );
    let error = edit(
        &mut p,
        r#"[{"op": "add_track", "id": "title_v2", "kind": "video"}]"#,
    )
    .unwrap_err();
    assert_eq!(error.message, "track \"title_v2\" already exists");
    edit(
        &mut p,
        r#"[{"op": "remove_clip", "clip": "title"}, {"op": "remove_composition", "id": "title"},
            {"op": "add_composition", "id": "fresh", "params": {"a": "b"}}]"#,
    )
    .unwrap();
    assert_eq!(p.compositions.keys().collect::<Vec<_>>(), ["fresh"]);
}

#[test]
fn edits_reach_sound_processing_and_keep_pan_keys_in_place() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "song", "fields": {"audio": {"channels": "mono", "highpass": 90,
                "pan": [{"t": 0, "v": -1}, {"t": 12, "v": 1}]}}},
            {"op": "set_track", "track": "m", "fields": {"audio": {"compressor": {"ratio": 4}}}},
            {"op": "split", "clip": "song", "at": 6},
            {"op": "trim", "clip": "song_2", "head": 3}]"#,
    )
    .unwrap();
    let first = p.clip_mut("song").unwrap().clone();
    let second = p.clip_mut("song_2").unwrap().clone();
    assert_eq!(first.audio.pan.at(6.0), Some(0.0));
    // Nine seconds into the original clip, three into what is left of the second half.
    assert_eq!(second.audio.pan.at(0.0), Some(0.5));
    assert_eq!(second.audio.highpass, Some(90.0));
    assert_eq!(p.tracks[1].audio.compressor.as_ref().unwrap().ratio, 4.0);
    assert!(p.to_json().contains(r#""audio": {"#));
    // Grouped, clips keep their own processing; the track the group's
    // clip lands on keeps its own, and other tracks lend theirs.
    edit(
        &mut p,
        r#"[{"op": "set_track", "track": "v1", "fields": {"audio": {"lowpass": 8000}}},
            {"op": "group", "clips": ["c", "song_2"], "composition": "end"}]"#,
    )
    .unwrap();
    let end = &p.compositions["end"];
    let lowpass: Vec<Option<f64>> = end.tracks.iter().map(|t| t.audio.lowpass).collect();
    let compressor: Vec<bool> = end
        .tracks
        .iter()
        .map(|t| t.audio.compressor.is_some())
        .collect();
    assert_eq!(layout(&p, "v1").last().unwrap(), "end 9 0 3");
    assert_eq!(
        lowpass,
        [None, None],
        "the group plays on v1, under its lowpass"
    );
    assert_eq!(compressor, [false, true], "song_2 keeps m's compressor");
    assert_eq!(
        p.clip_mut("song_2").unwrap().audio.channels,
        crate::project::Channels::Mono
    );
    edit(
        &mut p,
        r#"[{"op": "set_track", "track": "m", "fields": {"audio": null}}]"#,
    )
    .unwrap();
    assert_eq!(p.tracks[1].audio, Default::default());
}

#[test]
fn errors_name_what_exists() {
    let mut p = project();
    let error = edit(&mut p, r#"[{"op": "remove_clip", "clip": "zz"}]"#).unwrap_err();
    assert_eq!(
        (error.message.as_str(), error.hint.as_deref()),
        ("no clip named \"zz\"", Some("clips: a, b, c, song"))
    );
    let error = edit(
        &mut p,
        r#"[{"op": "set", "clip": "a", "fields": {"opacty": 1}}]"#,
    )
    .unwrap_err();
    assert!(
        error.message.contains("unknown field `opacty`"),
        "{}",
        error.message
    );
    let error = edit(&mut p, r#"[{"op": "remove_asset", "id": "music"}]"#).unwrap_err();
    assert_eq!(error.message, "asset \"music\" is used by song");
    assert!(
        serde_json::from_str::<Op>(r#"{"op": "trim", "clip": "a", "hed": 1}"#).is_err(),
        "unknown op fields are rejected"
    );
}

#[test]
fn saving_keeps_only_what_differs_from_the_defaults() {
    let text = project().to_json();
    assert!(
        !text.contains("opacity") && !text.contains("sample_rate") && !text.contains("\"in\": 0"),
        "{text}"
    );
    assert_eq!(Project::parse(&text).unwrap(), project());
}

/// The project's markers as `id at duration`.
fn timeline_markers(project: &Project) -> Vec<String> {
    project
        .markers
        .iter()
        .map(|m| format!("{} {} {}", m.id, m.at, m.duration))
        .collect()
}

/// Where marker `id` is on the project's timeline, if it is.
fn placed(project: &Project, id: &str) -> Option<(f64, f64)> {
    marker::place(project, None)
        .into_iter()
        .find(|placed| placed.id == id)
        .unwrap()
        .times()
}

/// The clip whose marker `id` is.
fn holder(project: &Project, id: &str) -> String {
    project
        .clips()
        .find(|(_, clip)| clip.markers.iter().any(|m| m.id == id))
        .map(|(_, clip)| clip.id.clone())
        .unwrap_or_default()
}

fn noting(project: &mut Project, ops: &str) -> Result<Vec<String>, EditError> {
    let ops: Vec<Op> = match ops.trim_start().starts_with('{') {
        true => vec![serde_json::from_str(ops).unwrap()],
        false => serde_json::from_str(ops).unwrap(),
    };
    let mut notes = Vec::new();
    for op in &ops {
        apply_noting(project, op, &mut notes)?;
    }
    Ok(notes)
}

const MARKED: &str = r#"[{"op": "add_marker", "id": "early", "at": 1},
    {"op": "add_marker", "id": "inside", "at": 4.5, "note": "in the cut"},
    {"op": "add_marker", "id": "late", "at": 11},
    {"op": "add_marker", "id": "across", "at": 3, "duration": 3},
    {"op": "add_marker", "id": "tail", "at": 4.8, "duration": 2}]"#;

#[test]
fn cuts_move_later_markers_and_collapse_those_inside() {
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    let notes = noting(&mut p, r#"[{"op": "cut", "start": 4, "end": 5}]"#).unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 1 0",
            "inside 4 0",
            "late 10 0",
            "across 3 2",
            "tail 4 1.8"
        ]
    );
    assert_eq!(notes.len(), 3, "{notes:#?}");
    assert!(notes[0].contains("inside was inside the removed 4.000-5.000: it is now at 4.000"));

    // Several ranges, as they were before the edit: 1-2 and 4-5, one
    // of them given by a marker that spans it.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    noting(
        &mut p,
        r#"[{"op": "add_marker", "id": "dead_air", "at": 4, "duration": 1},
            {"op": "cut_ranges", "ranges": [[1, 2], "@dead_air"]}]"#,
    )
    .unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 1 0",
            "inside 3 0",
            "late 9 0",
            "across 2 2",
            "tail 3 1.8",
            "dead_air 3 0"
        ]
    );
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 1", "a_2 1 12 2", "b 3 21 5", "c 8 40 2"]
    );
    // The same cut with times from markers and numbers.
    let mut q = project();
    noting(
        &mut q,
        r#"[{"op": "add_marker", "id": "from", "at": 4}, {"op": "cut", "start": "@from", "end": "@from+1"}]"#,
    )
    .unwrap();
    let mut r = project();
    noting(&mut r, r#"[{"op": "cut", "start": 4, "end": 5}]"#).unwrap();
    assert_eq!(layout(&q, "v1"), layout(&r, "v1"));
}

#[test]
fn ripple_edits_move_the_markers_of_their_timeline() {
    // Trimming a's tail by 1 with ripple takes 3-4 out of the timeline.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    noting(
        &mut p,
        r#"[{"op": "trim", "clip": "a", "tail": 1, "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 1 0",
            "inside 3.5 0",
            "late 10 0",
            "across 3 2",
            "tail 3.8 2"
        ]
    );
    // Its head: 0-1 goes, so everything after moves 1 earlier.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    let notes = noting(
        &mut p,
        r#"[{"op": "trim", "clip": "a", "head": 1.5, "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 0 0",
            "inside 3 0",
            "late 9.5 0",
            "across 1.5 3",
            "tail 3.3 2"
        ]
    );
    assert_eq!(notes.len(), 1, "{notes:#?}");
    // Lengthening it opens the timeline instead.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    noting(
        &mut p,
        r#"[{"op": "trim", "clip": "b", "tail": -1, "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 1 0",
            "inside 4.5 0",
            "late 12 0",
            "across 3 3",
            "tail 4.8 2"
        ]
    );
    // Without ripple nothing on the timeline moves.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    let before = timeline_markers(&p);
    noting(
        &mut p,
        r#"[{"op": "trim", "clip": "a", "tail": 1}, {"op": "remove_clip", "clip": "c"}, {"op": "move_clip", "clip": "b", "start": 5}]"#,
    )
    .unwrap();
    assert_eq!(timeline_markers(&p), before);
    // Removing b (4-10) with ripple takes its stretch out.
    let mut p = project();
    noting(&mut p, MARKED).unwrap();
    noting(
        &mut p,
        r#"[{"op": "remove_clip", "clip": "b", "ripple": true}]"#,
    )
    .unwrap();
    assert_eq!(
        timeline_markers(&p),
        [
            "early 1 0",
            "inside 4 0",
            "late 5 0",
            "across 3 1",
            "tail 4 0"
        ]
    );
}

#[test]
fn clip_markers_stay_on_their_moment_of_the_source() {
    let mut p = project();
    // b plays 20-26 of x at 4-10.
    noting(
        &mut p,
        r#"[{"op": "add_marker", "id": "laugh", "clip": "b", "at": 5, "note": "she laughs"},
            {"op": "add_marker", "id": "line", "clip": "b", "at": 8, "duration": 1}]"#,
    )
    .unwrap();
    let laugh = |p: &Project| {
        p.clips()
            .flat_map(|(_, c)| &c.markers)
            .find(|m| m.id == "laugh")
            .unwrap()
            .at
    };
    assert_eq!(laugh(&p), 21.0);
    assert_eq!(placed(&p, "laugh"), Some((5.0, 5.0)));
    assert_eq!(placed(&p, "line"), Some((8.0, 9.0)));

    // Moving the clip takes them along.
    let mut moved = p.clone();
    noting(
        &mut moved,
        r#"[{"op": "move_clip", "clip": "b", "start": 20}]"#,
    )
    .unwrap();
    assert_eq!(placed(&moved, "laugh"), Some((21.0, 21.0)));

    // Trimming its head past the moment hides it; lengthening it again
    // brings it back.
    let mut trimmed = p.clone();
    noting(&mut trimmed, r#"[{"op": "trim", "clip": "b", "head": 2}]"#).unwrap();
    assert_eq!(placed(&trimmed, "laugh"), None);
    assert_eq!(placed(&trimmed, "line"), Some((8.0, 9.0)));
    assert_eq!(laugh(&trimmed), 21.0);
    noting(
        &mut trimmed,
        r#"[{"op": "trim", "clip": "b", "head": -1.5}]"#,
    )
    .unwrap();
    assert_eq!(placed(&trimmed, "laugh"), Some((5.0, 5.0)));
    // A tail trimmed into a stretch shortens it.
    let mut tail = p.clone();
    noting(&mut tail, r#"[{"op": "trim", "clip": "b", "tail": 1.5}]"#).unwrap();
    assert_eq!(placed(&tail, "line"), Some((8.0, 8.5)));

    // Split: each half keeps what it shows, the second from the split on.
    let mut split = p.clone();
    noting(&mut split, r#"[{"op": "split", "clip": "b", "at": 5}]"#).unwrap();
    assert_eq!(
        (holder(&split, "laugh"), holder(&split, "line")),
        ("b_2".into(), "b_2".into())
    );
    assert_eq!(placed(&split, "laugh"), Some((5.0, 5.0)));
    let mut split = p.clone();
    noting(
        &mut split,
        r#"[{"op": "split", "clip": "b", "at": "@line"}]"#,
    )
    .unwrap();
    assert_eq!(
        (holder(&split, "laugh"), holder(&split, "line")),
        ("b".into(), "b_2".into())
    );

    // A cut through the clip: what is after it goes with the second
    // part, what is inside it stays with the first, trimmed away.
    let mut cut = p.clone();
    noting(&mut cut, r#"[{"op": "cut", "start": 4.5, "end": 6}]"#).unwrap();
    assert_eq!(
        (holder(&cut, "laugh"), placed(&cut, "laugh")),
        ("b".into(), None)
    );
    assert_eq!(
        (holder(&cut, "line"), placed(&cut, "line")),
        ("b_2".into(), Some((6.5, 7.5)))
    );

    // Speed: twice as fast the clip reaches 21 after 0.5 s, at half
    // speed after 2 s; a marker added on a fast clip is kept in source.
    for (speed, at) in [(2.0, 4.5), (0.5, 6.0)] {
        let mut sped = p.clone();
        noting(
            &mut sped,
            &format!(r#"[{{"op": "set", "clip": "b", "fields": {{"speed": {speed}}}}}]"#),
        )
        .unwrap();
        assert_eq!(placed(&sped, "laugh"), Some((at, at)), "speed {speed}");
    }
    let mut fast = project();
    noting(
        &mut fast,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": 2}},
            {"op": "add_marker", "id": "m", "clip": "b", "at": 5, "duration": 1}]"#,
    )
    .unwrap();
    let m = &fast.clip_mut("b").unwrap().markers[0];
    assert_eq!((m.at, m.duration), (22.0, 2.0));

    // Backwards b shows 26 at its start and 20 at its end: 21 is 1 s
    // before its end; split in two, the second half has it.
    let mut back = p.clone();
    noting(
        &mut back,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}}]"#,
    )
    .unwrap();
    assert_eq!(placed(&back, "laugh"), Some((9.0, 9.0)));
    assert_eq!(placed(&back, "line"), Some((5.0, 6.0)));
    noting(&mut back, r#"[{"op": "split", "clip": "b", "at": 7}]"#).unwrap();
    assert_eq!(
        (holder(&back, "laugh"), holder(&back, "line")),
        ("b_2".into(), "b".into())
    );
    assert_eq!(placed(&back, "laugh"), Some((9.0, 9.0)));
    let mut back = project();
    noting(
        &mut back,
        r#"[{"op": "set", "clip": "b", "fields": {"speed": -1}},
            {"op": "add_marker", "id": "m", "clip": "b", "at": 5, "duration": 1}]"#,
    )
    .unwrap();
    let m = &back.clip_mut("b").unwrap().markers[0];
    assert_eq!((m.at, m.duration), (24.0, 1.0));

    // Grouped into a composition, the clips' markers stay where they
    // were on the timeline.
    let mut grouped = p.clone();
    noting(
        &mut grouped,
        r#"[{"op": "group", "clips": ["a", "b"], "composition": "g"}]"#,
    )
    .unwrap();
    assert_eq!(placed(&grouped, "laugh"), Some((5.0, 5.0)));
    assert_eq!(placed(&grouped, "line"), Some((8.0, 9.0)));
    let inside = marker::place(&grouped, None)
        .into_iter()
        .find(|placed| placed.id == "laugh")
        .unwrap();
    assert_eq!(
        (inside.clip.as_deref(), inside.via.clone()),
        (Some("b"), vec!["g".to_string()])
    );
    // And it can be split inside the composition, at its own times.
    noting(
        &mut grouped,
        r#"[{"op": "split", "clip": "b", "at": "@laugh"}]"#,
    )
    .unwrap();
    assert_eq!(holder(&grouped, "laugh"), "b_2");
    // Removing the clip removes them.
    noting(&mut p, r#"[{"op": "remove_clip", "clip": "b"}]"#).unwrap();
    assert!(marker::ids(&p).is_empty());
}

#[test]
fn markers_are_added_changed_and_removed_with_checks() {
    let mut p = project();
    noting(
        &mut p,
        r#"[{"op": "add_marker", "id": "hook_end", "at": 4.2, "note": "hook ends"},
            {"op": "add_composition", "id": "title"},
            {"op": "add_marker", "id": "inner", "composition": "title", "at": 0.5},
            {"op": "add_marker", "id": "next", "at": "@hook_end+1"}]"#,
    )
    .unwrap();
    assert_eq!(timeline_markers(&p), ["hook_end 4.2 0", "next 5.2 0"]);
    assert_eq!(p.compositions["title"].markers[0].at, 0.5);
    let fails = |ops: &str| noting(&mut p.clone(), ops).unwrap_err();
    let error = fails(r#"{"op": "add_marker", "id": "hook_end", "at": 1}"#);
    assert_eq!(error.message, r#"marker "hook_end" already exists"#);
    let error = fails(r#"{"op": "add_marker", "id": "hook end", "at": 1}"#);
    assert!(error.message.contains("letters, digits and _"), "{error:?}");
    let error = fails(r#"{"op": "add_marker", "id": "m", "at": 1, "duration": -1}"#);
    assert!(error.message.contains("negative"), "{error:?}");
    let error = fails(r#"{"op": "add_marker", "id": "m", "at": 11, "clip": "b"}"#);
    assert!(
        error.message.contains("not inside clip b (4.000-10.000)"),
        "{error:?}"
    );
    let error = fails(r#"{"op": "add_marker", "id": "m", "at": 5, "clip": "b", "duration": 6}"#);
    assert!(error.message.contains("not inside clip b"), "{error:?}");
    let error = fails(r#"{"op": "add_marker", "id": "m", "at": "@outro"}"#);
    assert_eq!(
        (error.message.as_str(), error.hint.as_deref()),
        (
            r#"no marker named "outro" on this timeline"#,
            Some("markers: hook_end, next, inner")
        )
    );
    let error = fails(r#"{"op": "remove_marker", "id": "outro"}"#);
    assert_eq!(
        error.hint.as_deref(),
        Some("markers: hook_end, next, inner")
    );
    let error = fails(r#"{"op": "split", "clip": "b", "at": "@nowhere"}"#);
    assert!(error.message.contains("no marker named"), "{error:?}");
    let error = fails(r#"{"op": "cut", "start": "hook_end", "end": 6}"#);
    assert!(error.message.contains("starts with @"), "{error:?}");
    let error = fails(r#"{"op": "set_project", "fields": {"output": {}}}"#);
    assert_eq!(error.hint.as_deref(), Some("use set_output"));

    noting(
        &mut p,
        r#"[{"op": "set_marker", "id": "hook_end", "at": 4, "duration": 1, "note": "", "rename": "hook"},
            {"op": "remove_marker", "id": "next"},
            {"op": "set_project", "fields": {"note": "rough cut"}},
            {"op": "set", "clip": "a", "fields": {"note": "client wants it shorter"}},
            {"op": "set_track", "track": "m", "fields": {"note": "TODO: replace music"}},
            {"op": "set_composition", "composition": "title", "fields": {"note": "lower third"}}]"#,
    )
    .unwrap();
    assert_eq!(timeline_markers(&p), ["hook 4 1"]);
    assert_eq!(p.markers[0].note, None);
    assert_eq!(p.note.as_deref(), Some("rough cut"));
    assert_eq!(
        p.clip_mut("a").unwrap().note.as_deref(),
        Some("client wants it shorter")
    );
    assert_eq!(p.tracks[1].note.as_deref(), Some("TODO: replace music"));
    assert_eq!(p.compositions["title"].note.as_deref(), Some("lower third"));
    noting(&mut p, r#"{"op": "set_project", "fields": {"note": null}}"#).unwrap();
    assert_eq!(p.note, None);

    // A clip's marker is moved in timeline seconds, within its clip.
    noting(
        &mut p,
        r#"[{"op": "add_marker", "id": "laugh", "clip": "b", "at": 5},
            {"op": "set_marker", "id": "laugh", "at": 6.5, "note": "later"}]"#,
    )
    .unwrap();
    let laugh = &p.clip_mut("b").unwrap().markers[0];
    assert_eq!((laugh.at, laugh.note.as_deref()), (22.5, Some("later")));
    let error = noting(&mut p, r#"{"op": "set_marker", "id": "laugh", "at": 2}"#).unwrap_err();
    assert!(error.message.contains("not inside clip b"), "{error:?}");
}
/// Media for the beat edits: `x.mp4` 30 s of picture and sound,
/// `m.mp3` 60 s of music at 120 BPM in 4/4 from 0, a beat every 0.5 s.
struct Music;

impl Context for Music {
    fn rhythm(&self, path: &str) -> Result<Rhythm, String> {
        if path != "m.mp3" {
            return Err(format!("no rhythm for {path}"));
        }
        let beats = (0..120)
            .map(|i| crate::beats::Beat {
                time: i as f64 * 0.5,
                strength: 0.5,
                bar: Some(i / 4 + 1),
                position: Some(i % 4 + 1),
            })
            .collect();
        let onsets = (0..120)
            .map(|i| crate::beats::Onset {
                time: i as f64 * 0.5,
                strength: 0.5,
                accent: i == 16,
            })
            .collect();
        Ok(Rhythm {
            duration: 60.0,
            tempo: Some(120.0),
            confidence: 0.9,
            tempo_range: None,
            meter: Some(4),
            beats,
            onsets,
        })
    }

    fn problems(&self, project: &Project) -> Vec<Issue> {
        let probe = &mut |path: &std::path::Path| {
            let (seconds, video) = match path.file_name().and_then(|n| n.to_str()) {
                Some("x.mp4") => (30.0, true),
                Some("m.mp3") => (60.0, false),
                _ => return Err("missing".into()),
            };
            Ok(crate::MediaInfo {
                audio_streams: Vec::new(),
                duration: crate::Time::from_secs_f64(seconds),
                still: false,
                video: video.then(|| crate::VideoStreamInfo {
                    codec: "h264".into(),
                    width: 1920,
                    height: 1080,
                    fps: crate::FrameRate::new(30, 1),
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
                audio: Some(crate::AudioStreamInfo {
                    stream: 1,
                    layout: None,
                    channel_names: Vec::new(),
                    codec: "aac".into(),
                    sample_rate: 48_000,
                    channels: 2,
                }),
            })
        };
        crate::timeline::resolve(project, std::path::Path::new("/p"), probe)
            .err()
            .unwrap_or_default()
    }
}

fn with_music(project: &mut Project, ops: &str) -> Result<Vec<String>, EditError> {
    let ops: Vec<Op> = match ops.trim_start().starts_with('[') {
        true => serde_json::from_str(ops).unwrap(),
        false => vec![serde_json::from_str(ops).unwrap()],
    };
    let mut notes = Vec::new();
    for op in &ops {
        apply_in(project, op, &mut notes, &Music)?;
    }
    Ok(notes)
}

/// Track v1 holds a, b and c with cuts at 3.9 and 7.2; m holds the
/// song from 0, so its beats are on the half seconds of the timeline.
fn montage(b: &str, c: &str) -> Project {
    Project::parse(&format!(
        r#"{{"version": 1, "output": {{"width": 1920, "height": 1080, "fps": 30}},
            "assets": {{"x": {{"path": "x.mp4"}}, "music": {{"path": "m.mp3"}}}},
            "tracks": [
                {{"id": "v1", "kind": "video", "clips": [
                    {{"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 3.9}},
                    {{"id": "b", "asset": "x", "start": 3.9, {b}}},
                    {{"id": "c", "asset": "x", "start": 7.2, {c}}}]}},
                {{"id": "m", "kind": "audio", "clips": [{{"id": "song", "asset": "music", "start": 0, "duration": 12}}]}}
            ]}}"#
    ))
    .unwrap()
}

#[test]
fn snap_rolls_cuts_onto_the_nearest_beats() {
    let mut p = montage(
        r#""in": 20, "duration": 3.3"#,
        r#""in": 2, "duration": 2.8"#,
    );
    let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
    // 3.9 -> 4.0: a grows at its tail, b loses 0.1 at its head; 7.2 -> 7.0.
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 4", "b 4 20.1 3", "c 7 1.8 3"],
        "{notes:#?}"
    );
    assert!(
        notes[0].contains("cut a|b at 3.900 -> 4.000 (+0.100s)"),
        "{notes:#?}"
    );
    assert_eq!(notes.last().unwrap(), "snap: 2 cuts moved, 0 stayed");
    // On the beat already: nothing to do.
    let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
    assert_eq!(notes, ["snap: 0 cuts moved, 0 stayed"]);
}

#[test]
fn snap_follows_speed_and_playing_backwards() {
    // b plays at twice the speed; c backwards, ending on its in.
    let mut p = montage(
        r#""in": 20, "duration": 3.3, "speed": 2"#,
        r#""in": 2, "duration": 2.8, "speed": -1"#,
    );
    with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
    // b's head loses 0.1 s of timeline, 0.2 s of source; its end (in
    // 20.2 + 3.0 × 2 = 26.2) stays where it was (20 + 3.3 × 2).
    // c gains 0.2 s at its head, which played backwards is the top of
    // its stretch: in stays, it now plays 2 to 5 instead of 2 to 4.8.
    assert_eq!(layout(&p, "v1"), ["a 0 10 4", "b 4 20.2 3", "c 7 2 3"]);

    // Played backwards, c's tail moves its in.
    let mut p = montage(
        r#""in": 20, "duration": 3.3"#,
        r#""in": 2, "duration": 2.8, "speed": -1"#,
    );
    p.tracks[0].clips.push(
        serde_json::from_str(r#"{"id": "d", "asset": "x", "start": 10.1, "in": 3, "duration": 1}"#)
            .unwrap(),
    );
    p.tracks[0].clips[2].duration = 2.9;
    with_music(&mut p, r#"{"op": "snap", "clips": ["d"], "of": "song"}"#).unwrap();
    // Only the cut into d (10.1 -> 10.0) moves: c loses 0.1 at its
    // tail, which backwards is the bottom of its stretch.
    assert_eq!(
        layout(&p, "v1"),
        [
            "a 0 10 3.9",
            "b 3.9 20 3.3",
            "c 7.2 2.1 2.8",
            "d 10 2.9 1.1"
        ]
    );
}

#[test]
fn snap_leaves_a_cut_that_cannot_move_and_says_why() {
    // c has no source before its in; a's tail would run past the end
    // of x.mp4 (30 s); b's dissolve needs 0.2 s of a after its end.
    let mut p = montage(
        r#""in": 26.1, "duration": 3.3"#,
        r#""in": 0, "duration": 2.8"#,
    );
    p.tracks[0].clips[0].source_in = 26.1;
    let notes = with_music(
        &mut p,
        r#"{"op": "snap", "track": "v1", "of": "song", "within": 0.25}"#,
    )
    .unwrap();
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 26.1 3.9", "b 3.9 26.1 3.3", "c 7.2 0 2.8"],
        "{notes:#?}"
    );
    assert!(
        notes[0].contains("stays") && notes[0].contains("30"),
        "{notes:#?}"
    );
    assert!(
        notes[1].contains("stays") && notes[1].contains("source before its start"),
        "{notes:#?}"
    );
    assert_eq!(notes[2], "snap: 0 cuts moved, 2 stayed");

    // A transition that would lose its handles.
    let mut p = montage(
        r#""in": 20, "duration": 3.3"#,
        r#""in": 0.25, "duration": 2.8, "transition": {"kind": "dissolve", "duration": 0.4}"#,
    );
    let notes = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "song"}"#).unwrap();
    assert_eq!(layout(&p, "v1")[2], "c 7.2 0.25 2.8");
    assert!(
        notes[1].contains("needs 0.200s of its source before its in"),
        "{notes:#?}"
    );
    assert!(p.tracks[0].clips[2].transition.is_some());

    // Too far from any beat; and nothing to snap to without bars.
    let mut p = montage(
        r#""in": 20, "duration": 3.3"#,
        r#""in": 2, "duration": 2.8"#,
    );
    let notes = with_music(
        &mut p,
        r#"{"op": "snap", "track": "v1", "of": "song", "within": 0.05}"#,
    )
    .unwrap();
    assert!(
        notes[0].ends_with("stays, no beat within 0.05s"),
        "{notes:#?}"
    );
    let error = with_music(&mut p, r#"{"op": "snap", "track": "v1", "of": "a"}"#).unwrap_err();
    assert!(error.message.contains("no rhythm for x.mp4"), "{error:?}");
    let error = with_music(&mut p, r#"{"op": "snap", "of": "song"}"#).unwrap_err();
    assert!(error.message.contains("needs the track"), "{error:?}");
}

#[test]
fn mark_beats_puts_bars_on_the_music_clip() {
    let mut p = montage(
        r#""in": 20, "duration": 3.3"#,
        r#""in": 2, "duration": 2.8"#,
    );
    // The song from 1 s of the file, placed at 2 s: bars at 2, 4 … of
    // the file show at 3, 5 … of the timeline.
    let song = p.clip_mut("song").unwrap();
    (song.start, song.source_in, song.duration) = (2.0, 1.0, 9.0);
    let notes = with_music(&mut p, r#"{"op": "mark_beats", "clip": "song"}"#).unwrap();
    let marks: Vec<(String, f64)> = p
        .clip_mut("song")
        .unwrap()
        .markers
        .iter()
        .map(|m| (m.id.clone(), m.at))
        .collect();
    assert_eq!(
        marks,
        [
            ("bar_2", 2.0),
            ("bar_3", 4.0),
            ("bar_4", 6.0),
            ("bar_5", 8.0)
        ]
        .map(|(id, at)| (id.to_string(), at))
    );
    assert_eq!(
        notes,
        ["marked 4 bars of clip song: bar_2 at 3.000 to bar_5 at 9.000"]
    );
    let placed = marker::place(&p, None);
    assert_eq!(
        placed.iter().map(|m| m.start.unwrap()).collect::<Vec<_>>(),
        [3.0, 5.0, 7.0, 9.0]
    );

    // Again, every second beat within a range: the bars go, replaced.
    let notes = with_music(
        &mut p,
        r#"{"op": "mark_beats", "clip": "song", "what": "beats", "every": 2, "range": [3, 4.5], "prefix": "bar"}"#,
    )
    .unwrap();
    let marks: Vec<String> = p
        .clip_mut("song")
        .unwrap()
        .markers
        .iter()
        .map(|m| m.id.clone())
        .collect();
    assert_eq!(marks, ["bar_5", "bar_7"]);
    assert!(notes[0].ends_with("replacing 4 marked before"), "{notes:?}");

    // Accents, and ids that would clash.
    with_music(
        &mut p,
        r#"{"op": "mark_beats", "clip": "song", "what": "accents"}"#,
    )
    .unwrap();
    assert!(
        p.clip_mut("song")
            .unwrap()
            .markers
            .iter()
            .any(|m| m.id == "accent_1" && m.at == 8.0)
    );
    with_music(&mut p, r#"{"op": "add_marker", "id": "beat_3", "at": 1}"#).unwrap();
    let error = with_music(
        &mut p,
        r#"{"op": "mark_beats", "clip": "song", "what": "beats"}"#,
    )
    .unwrap_err();
    assert!(
        error.message.contains("\"beat_3\" is already used"),
        "{error:?}"
    );
}

#[test]
fn beats_are_placed_through_in_speed_and_direction() {
    let rhythm = Music.rhythm("m.mp3").unwrap();
    let clip = |fields: &str| -> Clip {
        serde_json::from_str(&format!(
            r#"{{"id": "s", "asset": "music", "start": 10, {fields}}}"#
        ))
        .unwrap()
    };
    let times = |clip: &Clip| -> Vec<f64> {
        beats::place(clip, &rhythm, Pick::Beats, 1)
            .iter()
            .map(|p| p.time)
            .collect()
    };
    // in 1.25: the file's 1.5, 2.0 … at 10.25, 10.75 …
    assert_eq!(
        times(&clip(r#""in": 1.25, "duration": 1.5"#)),
        [10.25, 10.75, 11.25]
    );
    // Twice as fast: two beats a second of the timeline.
    assert_eq!(
        times(&clip(r#""in": 1, "duration": 1, "speed": 2"#)),
        [10.0, 10.25, 10.5, 10.75]
    );
    // Backwards from 3 down to 1: the file's 3 is not played (the
    // clip ends before its in, at 12), 2.5 is at 10.5.
    assert_eq!(
        times(&clip(r#""in": 1, "duration": 2, "speed": -1"#)),
        [10.0, 10.5, 11.0, 11.5]
    );
    let backwards = beats::place(
        &clip(r#""in": 1, "duration": 2, "speed": -1"#),
        &rhythm,
        Pick::Beats,
        1,
    );
    assert_eq!(
        backwards.iter().map(|p| p.source).collect::<Vec<_>>(),
        [3.0, 2.5, 2.0, 1.5]
    );
    // A freeze frame plays none.
    assert!(times(&clip(r#""in": 1, "duration": 2, "speed": 0"#)).is_empty());
}

#[test]
fn set_reaches_one_nested_field_with_a_dotted_name() {
    let mut p = caption();
    let text =
        |p: &Project| serde_json::to_value(p.tracks[0].clips[0].text.as_ref().unwrap()).unwrap();
    let before = text(&p);
    // One field of the text; the rest (content, words, karaoke) stays.
    edit(
        &mut p,
        r##"{"op": "set", "clip": "t", "fields": {"text.font": "Anton.ttf", "text.outline": 0.1, "text.karaoke.active_color": "#ff0000"}}"##,
    )
    .unwrap();
    let after = text(&p);
    assert_eq!(after["font"], "Anton.ttf");
    assert_eq!(after["outline"], 0.1);
    assert_eq!(after["karaoke"]["active_color"], "#ff0000");
    assert_eq!(after["content"], before["content"]);
    assert_eq!(after["words"], before["words"]);
    // `null` at the end of a path removes only that field.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "t", "fields": {"text.font": null}}"#,
    )
    .unwrap();
    assert!(text(&p).get("font").is_none());
    assert_eq!(text(&p)["outline"], 0.1);
    // Objects on the way are made when missing.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "t", "fields": {"audio.highpass": 80}}"#,
    )
    .unwrap();
    assert_eq!(p.tracks[0].clips[0].audio.highpass, Some(80.0));

    // A number picks an item of a list: one word's font, then the word
    // whole; the others stay.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "t", "fields": {"text.words.1.font": "DejaVu Sans Bold"}}"#,
    )
    .unwrap();
    let words = text(&p)["words"].clone();
    assert_eq!(words[1]["font"], "DejaVu Sans Bold");
    assert_eq!(words[1]["text"], before["words"][1]["text"]);
    assert_eq!(words[0], before["words"][0]);
    edit(
        &mut p,
        r#"{"op": "set", "clip": "t", "fields": {"text.words.1": {"text": "two", "start": 1, "end": 2}}}"#,
    )
    .unwrap();
    assert_eq!(text(&p)["words"], before["words"]);

    // Values are not reached into, items not removed or made; unknown
    // fields are refused.
    for (fields, says) in [
        (r#"{"text.words.0": "x"}"#, "expected struct Word"),
        (r#"{"text.words.0": null}"#, "cannot be removed"),
        (
            r#"{"text.words.9.font": "x"}"#,
            "not an item of a list of 4",
        ),
        (
            r#"{"text.words.one.font": "x"}"#,
            "not an item of a list of 4",
        ),
        (
            r#"{"text.content.x": 1}"#,
            "`text.content` is not an object",
        ),
        (r#"{"text.": 1}"#, "is not a field name"),
        (r#"{"text.fnot": "a.ttf"}"#, "fnot"),
    ] {
        let error = edit(
            &mut p,
            &format!(r#"{{"op": "set", "clip": "t", "fields": {fields}}}"#),
        )
        .unwrap_err();
        assert!(error.message.contains(says), "{fields}: {}", error.message);
    }

    // A field without a dot is replaced whole, as it always was.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "t", "fields": {"text": {"content": "new"}}}"#,
    )
    .unwrap();
    let after = text(&p);
    assert_eq!(after["content"], "new");
    assert!(after.get("words").is_none() && after.get("outline").is_none());
}

#[test]
fn a_tagged_object_is_replaced_whole_unless_a_dotted_name_reaches_in() {
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "zoom", "duration": 0.5, "zoom": "out"}}}"#,
    )
    .unwrap();
    // Another kind: the whole transition, its `zoom` gone with the old one.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "whip", "duration": 0.3}}}"#,
    )
    .unwrap();
    assert_eq!(
        p.tracks[0].clips[1].transition.as_ref().unwrap().name(),
        "whip"
    );
    // One field of it: kept as it is otherwise.
    edit(
        &mut p,
        r#"{"op": "set", "clip": "b", "fields": {"transition.duration": 0.4}}"#,
    )
    .unwrap();
    let transition =
        serde_json::to_value(p.tracks[0].clips[1].transition.as_ref().unwrap()).unwrap();
    assert_eq!(
        (transition["kind"].as_str(), transition["duration"].as_f64()),
        (Some("whip"), Some(0.4))
    );
}

#[test]
fn set_with_a_track_sets_every_clip_of_it() {
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "set", "track": "v1", "fields": {"opacity": 0.5, "grade.saturation": 0}}"#,
    )
    .unwrap();
    for clip in &p.tracks[0].clips {
        let json = serde_json::to_value(clip).unwrap();
        assert_eq!(
            (
                json["opacity"].as_f64(),
                json["grade"]["saturation"].as_f64()
            ),
            (Some(0.5), Some(0.0)),
            "{}",
            clip.id
        );
    }
    assert!(
        serde_json::to_value(&p.tracks[1].clips[0])
            .unwrap()
            .get("grade")
            .is_none()
    );
    for (op, says) in [
        (
            r#"{"op": "set", "track": "v1", "clip": "a", "fields": {}}"#,
            "either `clip` or `track`",
        ),
        (
            r#"{"op": "set", "fields": {"opacity": 1}}"#,
            "either `clip` or `track`",
        ),
        (
            r#"{"op": "set", "track": "v1", "fields": {"id": "x"}}"#,
            "ids cannot be changed",
        ),
        (
            r#"{"op": "set", "track": "nope", "fields": {"opacity": 1}}"#,
            "nope",
        ),
    ] {
        let error = edit(&mut p, op).unwrap_err();
        assert!(error.message.contains(says), "{op}: {}", error.message);
    }
}

/// Media for `cut_silences`, at 20 fps so that 0.15 s is 3 frames:
/// `x.mp4` is silent in 8-11, 12-13, 15-15.3 and 19.4-30 of its own
/// seconds, `y.wav` in 4-8 and 20-22, `m.mp3` never; `t.mp4` is silent in
/// 12-14 and says a word at 12.9-13.1, and `p.png` has no sound.
struct Quiet;

impl Context for Quiet {
    fn rhythm(&self, _: &str) -> Result<Rhythm, String> {
        Err("no rhythm".into())
    }

    fn problems(&self, _: &Project) -> Vec<Issue> {
        Vec::new()
    }

    fn silences(&self, path: &str, threshold_db: f64) -> Result<Option<Vec<(f64, f64)>>, String> {
        assert_eq!(threshold_db, SILENCE_DB);
        Ok(match path {
            "x.mp4" => Some(vec![(8.0, 11.0), (12.0, 13.0), (15.0, 15.3), (19.4, 30.0)]),
            "y.wav" => Some(vec![(4.0, 8.0), (20.0, 22.0)]),
            "m.mp3" => Some(Vec::new()),
            "t.mp4" => Some(vec![(12.0, 14.0)]),
            "p.png" => None,
            _ => return Err(format!("cannot read {path}")),
        })
    }

    fn transcript(&self, path: &str) -> Result<crate::transcript::Transcript, String> {
        assert_eq!(path, "t.json");
        crate::transcript::Transcript::parse(
            r#"{"version": 1, "segments": [{"start": 12.9, "end": 13.1, "text": "hm",
                "words": [{"text": "hm", "start": 12.9, "end": 13.1}]}]}"#,
        )
    }
}

/// A project at 20 fps with these `tracks` (JSON), and the assets of [`Quiet`].
fn quiet_project(tracks: &str) -> Project {
    Project::parse(&format!(
        r#"{{"version": 1, "output": {{"width": 640, "height": 360, "fps": 20}},
            "assets": {{"x": {{"path": "x.mp4"}}, "y": {{"path": "y.wav"}}, "music": {{"path": "m.mp3"}},
                        "t": {{"path": "t.mp4", "transcript": "t.json"}}, "pic": {{"path": "p.png"}}}},
            "compositions": {{"talk": {{"tracks": [{{"id": "ct", "kind": "video", "clips": [
                {{"id": "inner", "asset": "x", "start": 0, "duration": 2}}]}}]}},
                              "card": {{"tracks": [{{"id": "cc", "kind": "video", "clips": [
                {{"id": "words", "text": {{"content": "Hi"}}, "start": 0, "duration": 2}}]}}]}}}},
            "tracks": {tracks}}}"#
    ))
    .unwrap()
}

fn quietly(project: &mut Project, op: &str) -> Result<Vec<String>, EditError> {
    let op: Op = serde_json::from_str(op).unwrap();
    let mut notes = Vec::new();
    apply_in(project, &op, &mut notes, &Quiet)?;
    Ok(notes)
}

/// The voice: clip a plays x from 10 for 10 s, so it is silent in 0-1,
/// 2-3, 5-5.3 and 9.4-10 of the timeline.
const VOICE: &str = r#"[{"id": "v1", "kind": "video", "clips": [
    {"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 10}]}]"#;

#[test]
fn cut_silences_cuts_mapped_silences_leaving_air_and_dead_air_whole() {
    let mut p = quiet_project(VOICE);
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "track": "v1"}"#).unwrap();
    // 0-1 starts the timeline: cut to 0.85. 2-3 keeps 0.15 each side.
    // 5-5.3 is shorter than 0.5 s. 9.4-10 ends it: cut from 9.55.
    assert_eq!(notes.last().unwrap(), "cut 3 silences, 2.000s");
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10.85 1.3", "a_2 1.3 12.85 6.7"],
        "{notes:?}"
    );

    // Exactly what cut_ranges does with those ranges.
    let mut by_hand = quiet_project(VOICE);
    edit(
        &mut by_hand,
        r#"{"op": "cut_ranges", "ranges": [[0, 0.85], [2.15, 2.85], [9.55, 10]]}"#,
    )
    .unwrap();
    assert_eq!(p, by_hand);

    // A longer min leaves the inner silence; a longer keep shrinks it.
    let mut p = quiet_project(VOICE);
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "min": 1}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 2 silences, 1.550s");
    let mut p = quiet_project(VOICE);
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "keep": 0.3}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 3 silences, 1.400s");
}

#[test]
fn cut_silences_follows_in_and_constant_speed_both_ways() {
    // Twice as fast, x from 10 to 20 in 5 s: 12-13 is at 1-1.5, too
    // short; 15-15.3 at 2.5-2.65; 8-11 at 0-0.5 is dead air before all.
    let mut p = quiet_project(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "y", "start": 0, "in": 0, "duration": 5, "speed": 2}]}]"#,
    );
    // y is silent at 4-8 (2-4 here) and plays to 10 (5): cut 2.15-3.85.
    let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 1 silence, 1.700s");
    assert_eq!(layout(&p, "v1"), ["a 0 0 2.15", "a_2 2.15 7.7 1.15"]);

    // Backwards, y from 10 to 0 over 10 s: 4-8 plays at 2-6.
    let mut p = quiet_project(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "y", "start": 0, "in": 0, "duration": 10, "speed": -1}]}]"#,
    );
    let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 1 silence, 3.700s");
    assert_eq!(p.tracks[0].clips.len(), 2);
    assert_eq!(p.tracks[0].clips[1].start, 2.15);
}

#[test]
fn cut_silences_listens_to_every_track_that_does_not_duck() {
    // v1 is silent at 2-3, a2 (y from 0) at 4-8: nowhere both but where
    // a2 alone plays, and m ducks so it does not count.
    let tracks = r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 6}]},
        {"id": "a2", "kind": "audio", "clips": [
            {"id": "b", "asset": "y", "start": 0, "duration": 10}]},
        {"id": "m", "kind": "audio", "duck": {"under": ["v1", "a2"]}, "clips": [
            {"id": "song", "asset": "music", "start": 0, "duration": 10}]}]"#;
    let mut p = quiet_project(tracks);
    let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
    // a ends at 6: from there a2 alone is silent to 8.
    assert_eq!(notes.last().unwrap(), "cut 1 silence, 1.700s", "{notes:?}");
    assert_eq!(layout(&p, "a2"), ["b 0 0 6.15", "b_2 6.15 7.85 2.15"]);
    assert_eq!(layout(&p, "m"), ["song 0 0 6.15", "song_2 6.15 7.85 2.15"]);

    // Listening to the music only, nothing is silent.
    let mut p = quiet_project(tracks);
    let error = quietly(&mut p, r#"{"op": "cut_silences", "track": "m"}"#).unwrap_err();
    assert!(error.message.contains("no silence to cut"), "{error:?}");
    assert!(error.hint.unwrap().contains("lower min"));
    // Listening to a alone: 0-1 and 2-3 (5-5.3 is short).
    let mut p = quiet_project(tracks);
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "clips": ["a"]}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 2 silences, 1.550s");
}

#[test]
fn cut_silences_leaves_gaps_and_clips_it_cannot_follow_alone() {
    // A gap from 4 to 6 between a (silent at its end, 3.4-4) and c
    // (silent at its start, 6-7): both cut inside the clips, the gap kept.
    let mut p = quiet_project(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "x", "start": 0, "in": 16, "duration": 4},
            {"id": "c", "asset": "y", "start": 6, "in": 7, "duration": 3}]}]"#,
    );
    let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 2 silences, 1.000s", "{notes:?}");
    assert_eq!(
        layout(&p, "v1"),
        [
            "a 0 16 3.55",
            "a_2 3.55 19.85 0.15",
            "c 5.7 7 0.15",
            "c_2 5.85 7.85 2.15"
        ]
    );

    // A ramp and a composition with sound over a's silence at 2-3 keep
    // it; a muted clip, a picture and a text-only composition do not.
    let over = |clip: &str| {
        format!(
            r#"[{{"id": "v1", "kind": "video", "clips": [
                {{"id": "a", "asset": "x", "start": 0, "in": 10, "duration": 9}}]}},
               {{"id": "v2", "kind": "video", "clips": [{clip}]}}]"#
        )
    };
    for (clip, kept) in [
        (
            r#"{"id": "r", "asset": "y", "start": 1.5, "duration": 2, "speed": [{"t": 0, "v": 1}, {"t": 2, "v": 2}]}"#,
            Some("r (a speed ramp)"),
        ),
        (
            r#"{"id": "r", "composition": "talk", "start": 1.5, "duration": 2}"#,
            Some("r (a composition with sound)"),
        ),
        (
            r#"{"id": "r", "asset": "y", "start": 1.5, "duration": 2, "mute": true}"#,
            None,
        ),
        (
            r#"{"id": "r", "asset": "pic", "start": 1.5, "duration": 2}"#,
            None,
        ),
        (
            r#"{"id": "r", "composition": "card", "start": 1.5, "duration": 2}"#,
            None,
        ),
    ] {
        let mut p = quiet_project(&over(clip));
        let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
        let cut_inner = p.tracks[0].clips.len() > 1;
        match kept {
            Some(named) => {
                assert!(!cut_inner, "{clip}: {notes:?}");
                assert_eq!(
                    notes[0],
                    format!("not listened to, so not cut into: {named}"),
                    "{clip}"
                );
            }
            None => assert!(cut_inner, "{clip}: {notes:?}"),
        }
    }
    // Named, a clip that plays no sound is said to decide nothing.
    let mut p = quiet_project(&over(
        r#"{"id": "r", "asset": "pic", "start": 1.5, "duration": 2}"#,
    ));
    let error = quietly(&mut p, r#"{"op": "cut_silences", "track": "v2"}"#).unwrap_err();
    assert!(error.message.contains("no silence"), "{error:?}");
}

#[test]
fn cut_silences_keeps_to_its_range_and_to_the_words_said() {
    let mut p = quiet_project(VOICE);
    p.markers.push(crate::project::Marker {
        id: "middle".into(),
        at: 1.5,
        duration: 3.0,
        note: None,
        chapter: None,
    });
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "range": "@middle"}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 1 silence, 0.700s");
    let mut p = quiet_project(VOICE);
    let notes = quietly(&mut p, r#"{"op": "cut_silences", "range": [5, 9]}"#);
    assert!(notes.unwrap_err().hint.unwrap().contains("threshold_db"));

    // t is silent at 12-14 but says "hm" at 12.9-13.1: two silences.
    let mut p = quiet_project(
        r#"[{"id": "v1", "kind": "video", "clips": [
            {"id": "a", "asset": "t", "start": 0, "in": 10, "duration": 6}]}]"#,
    );
    let notes = quietly(&mut p, r#"{"op": "cut_silences"}"#).unwrap();
    assert_eq!(notes.last().unwrap(), "cut 2 silences, 1.200s");
    assert_eq!(
        layout(&p, "v1"),
        ["a 0 10 2.15", "a_2 2.15 12.75 0.5", "a_3 2.65 13.85 2.15"]
    );
}

#[test]
fn cut_silences_says_what_is_wrong() {
    for (op, says) in [
        (
            r#"{"op": "cut_silences", "track": "v1", "clips": ["a"]}"#,
            "not both",
        ),
        (
            r#"{"op": "cut_silences", "track": "nope"}"#,
            "no track named",
        ),
        (
            r#"{"op": "cut_silences", "clips": ["inner"]}"#,
            "composition talk",
        ),
        (r#"{"op": "cut_silences", "keep": -1}"#, "keep is -1"),
    ] {
        let mut p = quiet_project(VOICE);
        let error = quietly(&mut p, op).unwrap_err();
        assert!(error.message.contains(says), "{op}: {}", error.message);
    }
    // Without the media at hand, it says so.
    let mut p = quiet_project(VOICE);
    let error = edit(&mut p, r#"{"op": "cut_silences"}"#).unwrap_err();
    assert!(
        error.message.contains("only the dukcut command"),
        "{error:?}"
    );
}

/// The clip's `scale` (or another field) as JSON.
fn field(project: &mut Project, clip: &str, name: &str) -> Value {
    let clip = project.clip_mut(clip).unwrap().clone();
    serde_json::to_value(&clip).unwrap()[name].clone()
}

/// The clip's scale and position on timeline frame `frame`, read as the
/// timeline reads keys: from the start of the frame the clip starts on.
fn framed(project: &mut Project, clip: &str, frame: i64) -> (f64, [f64; 2]) {
    let fps = project.output.fps;
    let clip = project.clip_mut(clip).unwrap().clone();
    let start = crate::Time::from_secs_f64(clip.start).round_to_frame(fps);
    let local = (fps.frame_time(frame) - fps.frame_time(start)).as_secs_f64();
    (
        clip.scale.at(local).unwrap().xy()[0],
        clip.position.at(local).unwrap(),
    )
}

/// That `project` is valid against its media, as before the edit: the
/// fixture's clip c already reads past the end of its asset.
fn assert_valid(project: &Project) {
    let problems = Music.problems(project);
    assert!(
        problems
            .iter()
            .all(|issue| issue.code == "source_overrun"
                && issue.path == "/tracks/0/clips/2/duration"),
        "{problems:?}"
    );
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn punch_in_writes_scale_keys_on_the_frames_around_the_range() {
    let mut p = project();
    let notes = noting(
        &mut p,
        r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "ramp": 0.2, "out": 0.4}"#,
    )
    .unwrap();
    // Clip b starts at 4: the ramp in ends at 5 (1 s in), the way back
    // starts at 7 (3 s in).
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.8, "v": 1.0, "ease": "in_out_cubic"}, {"t": 1.0, "v": 1.15},
                {"t": 3.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 3.4, "v": 1.0}]"#
        )
    );
    assert_eq!(
        field(&mut p, "b", "position"),
        Value::Null,
        "centred: scale only"
    );
    assert_eq!(notes, ["punch_in: clip b holds ×1.15 from 5.000 to 7.000"]);
    assert_valid(&p);
    // The other clips are untouched.
    assert_eq!(field(&mut p, "a", "scale"), Value::Null);

    // A scale set on the clip is multiplied; keyframe times are the
    // clip's own on the timeline whatever its `in` and `speed`.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"scale": 1.3, "speed": 2, "in": 3}},
            {"op": "punch_in", "clip": "b", "range": [5, 7], "scale": 1.2, "ease": "out_cubic", "ease_out": "in_cubic"}]"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.8, "v": 1.3, "ease": "out_cubic"}, {"t": 1.0, "v": 1.56},
                {"t": 3.0, "v": 1.56, "ease": "in_cubic"}, {"t": 3.2, "v": 1.3}]"#
        )
    );
    assert_valid(&p);
}

#[test]
fn punch_in_with_no_ramp_jumps_on_the_first_and_last_frame() {
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "punch_in", "track": "v1", "range": [5.5, 6.5], "ramp": 0, "scale": 1.25}"#,
    )
    .unwrap();
    // 5.5 s is frame 165, 6.5 s frame 195, at 30 fps.
    for (frame, scale) in [(163, 1.0), (164, 1.0), (165, 1.25), (194, 1.25), (195, 1.0)] {
        assert_eq!(framed(&mut p, "b", frame).0, scale, "frame {frame}");
    }
    assert_valid(&p);
    // On a frame time that the microseconds of a key cannot write
    // exactly, the jump still falls on that frame.
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "punch_in", "clip": "b", "range": [5.0333, 5.3667], "ramp": 0}"#,
    )
    .unwrap();
    for (frame, scale) in [(150, 1.0), (151, 1.15), (160, 1.15), (161, 1.0)] {
        assert_eq!(framed(&mut p, "b", frame).0, scale, "frame {frame}");
    }
}

#[test]
fn punch_in_on_a_track_stays_in_across_its_cuts() {
    // Across a then b: the ramp in on a, the way back on b.
    let mut p = project();
    let notes = noting(
        &mut p,
        r#"{"op": "punch_in", "track": "v1", "range": [3, 5]}"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "a", "scale"),
        json(r#"[{"t": 2.8, "v": 1.0, "ease": "in_out_cubic"}, {"t": 3.0, "v": 1.15}]"#)
    );
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.0, "v": 1.15}, {"t": 1.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 1.2, "v": 1.0}]"#
        )
    );
    assert_eq!(notes.len(), 2, "{notes:?}");
    // Across all three: b, inside, is pushed in throughout.
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "punch_in", "track": "v1", "range": [3, 11]}"#,
    )
    .unwrap();
    assert_eq!(field(&mut p, "b", "scale"), json("1.15"));
    assert_eq!(
        field(&mut p, "c", "scale"),
        json(
            r#"[{"t": 0.0, "v": 1.15}, {"t": 1.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 1.2, "v": 1.0}]"#
        )
    );
    for frame in 89..=336 {
        let clip = match frame {
            ..120 => "a",
            120..300 => "b",
            _ => "c",
        };
        let scale = framed(&mut p, clip, frame).0;
        match frame {
            90..330 => assert_eq!(scale, 1.15, "frame {frame}"),
            336 => assert_eq!(scale, 1.0),
            _ => assert!((1.0..=1.15).contains(&scale)),
        }
    }
    assert_valid(&p);
}

#[test]
fn punch_in_shortens_ramps_that_do_not_fit_and_says_so() {
    let mut p = project();
    let notes = noting(
        &mut p,
        r#"{"op": "punch_in", "clip": "b", "range": [4.1, 9.9], "ramp": 0.5}"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.0, "v": 1.0, "ease": "in_out_cubic"}, {"t": 0.1, "v": 1.15},
                {"t": 5.9, "v": 1.15, "ease": "in_out_cubic"}, {"t": 6.0, "v": 1.0}]"#
        )
    );
    assert_eq!(
        notes[..2],
        [
            "punch_in: the ramp in on clip b is shortened to 0.100s, all there is between its start and 4.100",
            "punch_in: the ramp out on clip b is shortened to 0.100s, all there is between 9.900 and its end",
        ]
    );
    // Held from the clip's first frame, it starts pushed in: a hard punch
    // on the cut.
    let mut p = project();
    let notes = noting(
        &mut p,
        r#"{"op": "punch_in", "track": "v1", "range": [4, 5]}"#,
    )
    .unwrap();
    assert_eq!(field(&mut p, "a", "scale"), Value::Null);
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.0, "v": 1.15}, {"t": 1.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 1.2, "v": 1.0}]"#
        )
    );
    assert!(
        notes[0].contains("ramp in on clip b is a hard punch"),
        "{notes:?}"
    );
}

#[test]
fn punch_in_on_a_point_keeps_it_where_it_is() {
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "to": [0.5, -0.5], "scale": 1.2}"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "b", "position"),
        json(
            r#"[{"t": 0.8, "v": [0.0, 0.0], "ease": "in_out_cubic"}, {"t": 1.0, "v": [-0.1, 0.1]},
                {"t": 3.0, "v": [-0.1, 0.1], "ease": "in_out_cubic"}, {"t": 3.2, "v": [0.0, 0.0]}]"#
        )
    );
    // At every frame the point [0.5, -0.5] of the canvas shows the same
    // point of the picture: its offset from the centre grows with scale.
    for frame in 140..=200 {
        let (scale, position) = framed(&mut p, "b", frame);
        for (axis, target) in [0.5, -0.5].into_iter().enumerate() {
            let picture = (target - position[axis]) / scale;
            assert!((picture - target).abs() < 1e-9, "frame {frame}: {picture}");
        }
    }
    // An off-centre clip without `to` grows about its own centre.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"position": [0.5, 0.5], "scale": 0.5}},
            {"op": "punch_in", "clip": "b", "range": [5, 7]}]"#,
    )
    .unwrap();
    assert_eq!(field(&mut p, "b", "position"), json("[0.5, 0.5]"));
    assert_valid(&p);
}

#[test]
fn punch_ins_add_up_on_one_clip_unless_they_overlap() {
    let mut p = project();
    // Two in one edit, the second ending where the first came back.
    edit(
        &mut p,
        r#"[{"op": "punch_in", "clip": "b", "range": [5, 6]},
            {"op": "punch_in", "clip": "b", "range": [8, 9], "scale": 1.1, "ramp": 0},
            {"op": "punch_in", "clip": "b", "range": [6.4, 7]}]"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "b", "scale"),
        json(
            r#"[{"t": 0.8, "v": 1.0, "ease": "in_out_cubic"}, {"t": 1.0, "v": 1.15},
                {"t": 2.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 2.2, "v": 1.0, "ease": "in_out_cubic"},
                {"t": 2.4, "v": 1.15}, {"t": 3.0, "v": 1.15, "ease": "in_out_cubic"}, {"t": 3.2, "v": 1.0},
                {"t": 3.966666, "v": 1.0, "ease": "hold"}, {"t": 4.0, "v": 1.1, "ease": "hold"}, {"t": 5.0, "v": 1.0}]"#
        )
    );
    assert_valid(&p);

    let error = edit(
        &mut p,
        r#"{"op": "punch_in", "track": "v1", "range": [6.9, 7.5]}"#,
    )
    .unwrap_err();
    assert_eq!(
        error.message,
        "clip b: scale already moves between 7.000 and 7.200, where this punch_in would be"
    );
    // A pull-out is fine; a scale of 0 is not.
    let mut p = project();
    edit(
        &mut p,
        r#"{"op": "punch_in", "clip": "c", "range": [10.5, 11], "scale": 0.8}"#,
    )
    .unwrap();
    assert_valid(&p);
}

#[test]
fn punch_in_takes_a_marker_that_spans_the_stretch() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_marker", "id": "hook", "at": 5, "duration": 2},
            {"op": "punch_in", "track": "v1", "range": "@hook", "out": 0.4}]"#,
    )
    .unwrap();
    let mut q = project();
    edit(
        &mut q,
        r#"{"op": "punch_in", "track": "v1", "range": [5, 7], "out": 0.4}"#,
    )
    .unwrap();
    assert_eq!(field(&mut p, "b", "scale"), field(&mut q, "b", "scale"));
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_marker", "id": "word", "at": 5},
            {"op": "punch_in", "track": "v1", "range": ["@word", "@word+2"], "out": 0.4}]"#,
    )
    .unwrap();
    assert_eq!(field(&mut p, "b", "scale"), field(&mut q, "b", "scale"));
}

#[test]
fn splitting_a_punched_clip_keeps_the_picture_on_both_sides() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "punch_in", "clip": "b", "range": [5.1, 6.0333], "to": [0.3, 0.2]},
            {"op": "punch_in", "clip": "b", "range": [7.0333, 8], "ramp": 0}]"#,
    )
    .unwrap();
    let whole = p.clone();
    // At frames: 5.5 in the first ramp, 6 in its hold, 7 the frame before
    // the second one jumps.
    for at in ["5.5", "6", "7"] {
        let mut p = whole.clone();
        edit(
            &mut p,
            &format!(r#"{{"op": "split", "clip": "b", "at": {at}}}"#),
        )
        .unwrap();
        let mut whole = whole.clone();
        let cut = crate::Time::from_secs_f64(at.parse().unwrap()).round_to_frame(p.output.fps);
        for frame in 120..300 {
            let half = match frame < cut {
                true => "b",
                false => "b_2",
            };
            let (now, was) = (framed(&mut p, half, frame), framed(&mut whole, "b", frame));
            let near = (now.0 - was.0).abs() < 1e-9
                && (0..2).all(|axis| (now.1[axis] - was.1[axis]).abs() < 1e-9);
            assert!(near, "split at {at}, frame {frame}: {now:?} {was:?}");
        }
    }
}

#[test]
fn punch_in_says_what_is_wrong() {
    for (op, says) in [
        (
            r#"{"op": "punch_in", "range": [5, 7]}"#,
            "either `track` or `clip`",
        ),
        (
            r#"{"op": "punch_in", "track": "v1", "clip": "b", "range": [5, 7]}"#,
            "either `track` or `clip`",
        ),
        (
            r#"{"op": "punch_in", "track": "nope", "range": [5, 7]}"#,
            "no track named",
        ),
        (
            r#"{"op": "punch_in", "clip": "nope", "range": [5, 7]}"#,
            "no clip named",
        ),
        (
            r#"{"op": "punch_in", "track": "m", "range": [5, 7]}"#,
            "audio track",
        ),
        (
            r#"{"op": "punch_in", "track": "v1", "range": [13, 14]}"#,
            "no clip of track v1 plays between 13.000 and 14.000",
        ),
        (
            r#"{"op": "punch_in", "clip": "a", "range": [5, 7]}"#,
            "clip a (0.000-4.000) does not play",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": [7, 5]}"#,
            "not at least a frame",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "scale": 0}"#,
            "scale is 0",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "ramp": -1}"#,
            "ramp is -1",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "to": [2, 0]}"#,
            "point on the canvas",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": [5, 7], "ease": {"kind": "steps", "count": 0}}"#,
            "ease has a steps ease",
        ),
        (
            r#"{"op": "punch_in", "clip": "b", "range": "@nope"}"#,
            "nope",
        ),
    ] {
        let mut p = project();
        let error = edit(&mut p, op).unwrap_err();
        assert!(error.message.contains(says), "{op}: {}", error.message);
    }
}

#[test]
fn styles_are_added_set_and_removed_and_clips_take_them_on() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_track", "id": "subs", "kind": "video"},
            {"op": "add_clip", "track": "subs", "clip": {"id": "s1", "start": 0, "duration": 1, "text": {"content": "a"}}},
            {"op": "add_clip", "track": "subs", "clip": {"id": "s2", "start": 1, "duration": 1, "text": {"content": "b", "size": 0.1}}},
            {"op": "add_style", "id": "caption", "fields": {"size": 0.07, "karaoke": {"entrance": "pop"}}}]"#,
    )
    .unwrap();
    assert_eq!(p.styles["caption"].size, Some(0.07));
    let error = edit(&mut p, r#"{"op": "add_style", "id": "caption"}"#).unwrap_err();
    assert!(error.message.contains("already exists"));
    let error = edit(
        &mut p,
        r#"{"op": "add_style", "id": "x", "fields": {"content": "no"}}"#,
    )
    .unwrap_err();
    assert!(error.message.contains("unknown field"), "{}", error.message);

    // Dotted names reach inside, a field replaces whole, null removes.
    edit(
        &mut p,
        r##"{"op": "set_style", "style": "caption", "fields": {"karaoke.active_color": "#ff0000", "outline": 0.1, "size": null}}"##,
    )
    .unwrap();
    let style = &p.styles["caption"];
    assert_eq!(style.size, None);
    assert_eq!(style.outline, Some(0.1));
    let karaoke = style.karaoke.as_ref().unwrap();
    assert_eq!(karaoke.entrance, crate::project::Entrance::Pop);
    assert_eq!(karaoke.active_color, crate::project::Color([255, 0, 0]));
    let error = edit(
        &mut p,
        r#"{"op": "set_style", "style": "nope", "fields": {}}"#,
    )
    .unwrap_err();
    assert_eq!(error.hint.as_deref(), Some("styles: caption"));

    // `set` with a track restyles all of its clips; their own fields stay.
    edit(
        &mut p,
        r#"{"op": "set", "track": "subs", "fields": {"text.style": "caption"}}"#,
    )
    .unwrap();
    let text = |p: &Project, id: &str| {
        p.clips()
            .find(|(_, clip)| clip.id == id)
            .and_then(|(_, clip)| clip.text.clone())
            .unwrap()
    };
    assert_eq!(text(&p, "s1").style.as_deref(), Some("caption"));
    assert_eq!(text(&p, "s2").style.as_deref(), Some("caption"));
    assert_eq!(text(&p, "s2").size, 0.1);
    assert_eq!(text(&p, "s1").content, "a");

    let error = edit(&mut p, r#"{"op": "remove_style", "id": "caption"}"#).unwrap_err();
    assert_eq!(error.message, r#"style "caption" is used by s1, s2"#);
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "s1", "fields": {"text.style": null}},
            {"op": "set", "clip": "s2", "fields": {"text": {"content": "b"}}},
            {"op": "remove_style", "id": "caption"}]"#,
    )
    .unwrap();
    assert!(p.styles.is_empty());
    assert_eq!(text(&p, "s1").style, None);
    let error = edit(&mut p, r#"{"op": "remove_style", "id": "caption"}"#).unwrap_err();
    assert_eq!(error.hint.as_deref(), Some("styles: none"));
    let error = edit(&mut p, r#"{"op": "set_project", "fields": {"styles": {}}}"#).unwrap_err();
    assert_eq!(
        error.hint.as_deref(),
        Some("use add_style, set_style and remove_style")
    );
}

#[test]
fn a_style_change_is_listed_with_the_clips_it_changes() {
    let mut old = project();
    edit(
        &mut old,
        r#"[{"op": "add_track", "id": "subs", "kind": "video"},
            {"op": "add_style", "id": "caption", "fields": {"size": 0.07}},
            {"op": "add_clip", "track": "subs", "clip": {"id": "s1", "start": 0, "duration": 1, "text": {"style": "caption", "content": "a"}}}]"#,
    )
    .unwrap();
    let mut new = old.clone();
    edit(
        &mut new,
        r#"[{"op": "set_style", "style": "caption", "fields": {"size": 0.08}},
            {"op": "add_style", "id": "title", "fields": {}}]"#,
    )
    .unwrap();
    assert_eq!(
        crate::diff::diff(&old, &new),
        [
            "~ style caption size 0.07 -> 0.08 (1 clip)",
            "+ style title"
        ]
    );
}

#[test]
fn censor_writes_an_adjustment_clip_with_a_mask_on_a_track_on_top() {
    let mut p = project();
    // Clip b enters with a dissolve and shows from 3.75 (half of it).
    edit(&mut p, r#"{"op": "set", "clip": "b", "fields": {"transition": {"kind": "dissolve", "duration": 0.5}}}"#).unwrap();
    let notes = noting(
        &mut p,
        r#"{"op": "censor", "clip": "b",
            "region": {"kind": "ellipse", "size": [0.1, 0.2], "position": [{"t": 0, "v": [0, 0]}, {"t": 2, "v": [0.5, 0]}], "feather": 0.02}}"#,
    )
    .unwrap();
    assert_eq!(p.tracks.last().unwrap().id, "censor");
    let clip = serde_json::to_value(p.clip_mut("censor").unwrap().clone()).unwrap();
    // The feather is added outside: 0.02 of the height, 0.01125 of the width.
    assert_eq!(
        clip,
        json(
            r#"{"id": "censor", "adjustment": {}, "start": 3.733333, "duration": 6.266667,
                "mask": {"kind": "ellipse", "size": [0.11125, 0.22],
                         "position": [{"t": 0.0, "v": [0.0, 0.0]}, {"t": 2.0, "v": [0.5, 0.0]}], "feather": 0.02},
                "effects": {"pixelate": 0.023}}"#
        ),
        "rounded out to frames, blocks an eighth of the region's shorter side, 0.178"
    );
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_valid(&p);

    // A blur on a track named, a cover, and what is refused.
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_track", "id": "top", "kind": "video"},
            {"op": "censor", "range": [1, 2], "region": {"size": [0.2, 0.2]}, "how": "blur", "track": "top"},
            {"op": "censor", "range": [1, 2], "region": {"size": [0.2, 0.2]}, "how": "cover", "track": "top"}]"#,
    )
    .unwrap();
    assert_eq!(
        field(&mut p, "censor", "effects"),
        json(r#"{"blur": 0.05}"#)
    );
    assert_eq!(
        field(&mut p, "censor2", "grade"),
        json(r#"{"contrast": 0.0}"#)
    );
    let refused = |op: &str| edit(&mut project(), op).unwrap_err().message;
    assert!(refused(r#"{"op": "censor", "region": {}}"#).contains("either `clip` or `range`"));
    assert!(
        refused(r#"{"op": "censor", "clip": "b", "region": {}, "track": "m"}"#)
            .contains("not a video track")
    );
    assert!(
        refused(
            r#"[{"op": "add_track", "id": "low", "kind": "video", "index": 0},
                    {"op": "censor", "clip": "b", "region": {}, "track": "low"}]"#
        )
        .contains("not above")
    );
}

#[test]
fn a_matte_follows_splits_and_cuts_and_its_track_stays_while_used() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "add_track", "id": "words", "kind": "video"},
            {"op": "add_clip", "track": "words", "clip": {"id": "w", "shape": {"size": [1, 1]}, "start": 3, "duration": 6}},
            {"op": "set", "clip": "b", "fields": {"matte": {"track": "words", "from": "luma"}}},
            {"op": "split", "clip": "b", "at": 7},
            {"op": "split", "clip": "w", "at": 5},
            {"op": "cut", "start": 1, "end": 2}]"#,
    )
    .unwrap();
    // Both halves of the clip keep the track; both halves of what is on
    // it stay there, the matte.
    let matted: Vec<&str> = p
        .clips()
        .filter(|(_, clip)| clip.matte.as_ref().is_some_and(|m| m.track == "words"))
        .map(|(_, clip)| clip.id.as_str())
        .collect();
    assert_eq!(matted, ["b", "b_2"]);
    assert_eq!(layout(&p, "words"), ["w 2 0 2", "w_2 4 2 4"]);

    let error = edit(&mut p, r#"{"op": "remove_track", "id": "words"}"#).unwrap_err();
    assert_eq!(error.message, "track words is the matte of clip b");
    assert!(error.hint.unwrap().contains("set matte of clip b to null"));
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"matte": null}},
            {"op": "set", "clip": "b_2", "fields": {"matte": null}},
            {"op": "remove_track", "id": "words"}]"#,
    )
    .unwrap();
}

#[test]
fn a_sound_crossing_goes_where_a_transition_would() {
    let mut p = project();
    edit(
        &mut p,
        r#"[{"op": "set", "clip": "b", "fields": {"audio.crossfade": 0.02, "audio.split": 0.5, "audio.curve": "exp"}},
            {"op": "set_track", "track": "v1", "fields": {"audio.crossfade": 0.01}},
            {"op": "split", "clip": "b", "at": 7}]"#,
    )
    .unwrap();
    let (first, second) = (
        p.clip_mut("b").unwrap().audio.clone(),
        p.clip_mut("b_2").unwrap().audio.clone(),
    );
    assert_eq!((first.crossfade, first.split), (0.02, 0.5));
    // The cut between the halves is a plain one; their fades keep the curve.
    assert_eq!((second.crossfade, second.split), (0.0, 0.0));
    assert_eq!(second.curve, Some(crate::project::FadeCurve::Exp));
    assert_eq!(p.tracks[0].audio.crossfade, 0.01);
    // With nothing left before it to cross from, it is dropped.
    edit(&mut p, r#"{"op": "remove_clip", "clip": "a"}"#).unwrap();
    let audio = &p.clip_mut("b").unwrap().audio;
    assert_eq!((audio.crossfade, audio.split), (0.0, 0.0));
}

/// The media of a camera and a recorder, matched as given.
struct Matched(crate::sync::Match);

impl Context for Matched {
    fn rhythm(&self, _: &str) -> Result<Rhythm, String> {
        Err("no rhythm".into())
    }

    fn problems(&self, _: &Project) -> Vec<Issue> {
        Vec::new()
    }

    fn sync(&self, _: &str, _: &str) -> Result<crate::sync::Match, String> {
        Ok(self.0)
    }
}

#[test]
fn sync_puts_the_clip_on_a_frame_its_rest_in_in_and_trims_what_its_file_lacks() {
    let project: Project = serde_json::from_str(
        r#"{"version": 1, "output": {"width": 64, "height": 36, "fps": 30},
            "assets": {"cam": {"path": "cam.mp4"}, "rec": {"path": "rec.wav"}},
            "tracks": [
              {"id": "v", "kind": "video", "clips": [{"id": "cam", "asset": "cam", "start": 0, "duration": 10}]},
              {"id": "a", "kind": "audio", "clips": [{"id": "rec", "asset": "rec", "start": 0, "duration": 12}]}]}"#,
    )
    .unwrap();
    let found = |offset: f64, drift_ppm: Option<f64>, confidence: f64| {
        Matched(crate::sync::Match {
            offset,
            confidence,
            drift_ppm,
            overlap: 8.0,
            reference_duration: 12.0,
            duration: 10.0,
        })
    };
    let run = |project: &Project, op: &str, media: &Matched| {
        let mut project = project.clone();
        let mut notes = Vec::new();
        let op: Op = serde_json::from_str(op).unwrap();
        apply_in(&mut project, &op, &mut notes, media).map(|()| {
            let cam = project.clip_mut("cam").unwrap().clone();
            (cam, notes)
        })
    };
    let moved = r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec"}"#;
    // The camera began 1.01 s into the recorder: frame 30 would come before
    // its first sample, so frame 31, 0.023333 s into it.
    let (cam, notes) = run(&project, moved, &found(1.01, None, 0.9)).unwrap();
    assert_eq!((cam.start, cam.source_in), (1.033333, 0.023333));
    assert!((cam.duration - 9.976667).abs() < 1e-6, "{cam:?}");
    assert!(
        notes[0].starts_with("cam: starts 1.0100 s into the reference"),
        "{notes:?}"
    );
    // It began 2.5 s before: what it has before the recorder's start is
    // trimmed off its head.
    let (cam, _) = run(&project, moved, &found(-2.5, None, 0.9)).unwrap();
    assert_eq!((cam.start, cam.source_in, cam.duration), (0.0, 2.5, 7.5));
    // Kept in place, it plays from 2.5 s in.
    let kept = r#"{"op": "sync", "clips": ["rec", "cam"], "adjust": "in", "mute": "others"}"#;
    let (cam, _) = run(&project, kept, &found(-2.5, None, 0.9)).unwrap();
    assert_eq!(
        (cam.start, cam.source_in, cam.duration, cam.mute),
        (0.0, 2.5, 7.5, true)
    );
    // Drift, corrected as a speed that resamples.
    let drifting = r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec", "drift": true}"#;
    let (cam, notes) = run(&project, drifting, &found(-2.5, Some(40.0), 0.9)).unwrap();
    assert_eq!(cam.speed, crate::project::Animated::Fixed(1.00004));
    assert_eq!(cam.pitch, crate::project::Pitch::Shift);
    assert!(
        notes[0].contains("drift +40.0 ppm (corrected with speed)"),
        "{notes:?}"
    );
    // Unsure: refused, unless forced.
    let error = run(&project, moved, &found(1.0, None, 0.3)).unwrap_err();
    assert!(error.message.contains("confidence 0.30"), "{error:?}");
    let forced = r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec", "force": true}"#;
    assert!(run(&project, forced, &found(1.0, None, 0.3)).is_ok());
    let wrong = r#"{"op": "sync", "clips": ["cam", "rec"], "asset": "cam"}"#;
    assert!(run(&project, wrong, &found(1.0, None, 0.9)).is_err());
}
