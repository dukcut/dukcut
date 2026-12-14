//! Resolving a project's tracks and compositions into a [`Timeline`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::validate::{
    ClipAt, animation_issues, audio_issues, chroma_key_issue, crop_issue, crossfade_issues,
    curve_issues, fade_issues, gradient_issues, inapplicable_issues, link_mattes, link_visualizers,
    loop_issue, mask_issues, mixing_issues, overlap_issues, overrun_issue, shadow_issues,
    shape_issues, shutter_issue, speed_issue, style_issues, text_issues, time_issues,
    transition_issues, visualizer_issues,
};
use super::{
    Clip, Duck, Entering, Font, Hears, Issue, Media, Nested, Source, Timeline, Track, Visualizer,
    pointer,
};
use crate::cube::Cube;
use crate::project::{self, Animated, Project, Text};
use crate::transcript::Transcript;
use crate::{FrameRate, MediaInfo, Time, TrackKind, Unreadable};

/// Validates `project` and resolves it against its media.
///
/// `base` is the directory asset paths are relative to. `probe` inspects one
/// media file; it is called once per asset that a clip uses. Every problem
/// found is reported, not just the first.
pub fn resolve(
    project: &Project,
    base: &Path,
    probe: &mut dyn FnMut(&Path) -> Result<MediaInfo, Unreadable>,
) -> Result<Timeline, Vec<Issue>> {
    let mut issues = Vec::new();
    let output = &project.output;

    if project.version != project::VERSION {
        issues.push(
            Issue::new(
                "unsupported_version",
                "/version",
                format!("version {} is not supported", project.version),
            )
            .hint(format!("set version to {}", project::VERSION)),
        );
    }
    for (name, value) in [("width", output.width), ("height", output.height)] {
        if value == 0 || value % 2 != 0 || value > 8192 {
            issues.push(
                Issue::new(
                    "invalid_size",
                    format!("/output/{name}"),
                    format!("{name} is {value}"),
                )
                .hint("use an even number between 2 and 8192"),
            );
        }
    }
    if !(8_000..=192_000).contains(&output.sample_rate) {
        issues.push(
            Issue::new(
                "invalid_sample_rate",
                "/output/sample_rate",
                format!("sample_rate is {}", output.sample_rate),
            )
            .hint("use 48000"),
        );
    }

    if let project::Background::Gradient(gradient) = &output.background {
        issues.extend(gradient_issues(
            gradient,
            "/output/background",
            "output background",
        ));
    }

    if let Some(blur) = &output.motion_blur {
        issues.extend(shutter_issue(blur, |code, message| {
            Issue::new(
                code,
                "/output/motion_blur/shutter",
                format!("output {message}"),
            )
        }));
    }
    issues.extend(crate::marker::issues(project));
    for (index, entry) in project
        .check
        .iter()
        .flat_map(|check| check.ignore.iter())
        .enumerate()
    {
        if let Err(problem) = project::check_ignore_entry(entry) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("/check/ignore/{index}"),
                    format!("check.ignore entry {entry:?}: {problem}"),
                )
                .hint(format!(
                    "use a code, or a code and a clip or track id as in \"upscaled:logo\"; the codes are {}",
                    project::CheckRule::codes()
                )),
            );
        }
    }
    // Each style once, where it is defined; a clip that uses one with
    // problems is resolved without it rather than reported again.
    let mut broken_styles = BTreeSet::new();
    for (id, style) in &project.styles {
        let found = style_issues(id, style, base);
        if !found.is_empty() {
            broken_styles.insert(id.as_str());
        }
        issues.extend(found);
    }
    for (index, entry) in project.fonts.iter().enumerate() {
        if !base.join(entry).exists() {
            issues.push(
                Issue::new(
                    "font_unreadable",
                    format!("/fonts/{index}"),
                    format!("no font folder or file at {}", base.join(entry).display()),
                )
                .hint("paths are relative to the project file; remove the entry or fix the path"),
            );
        }
    }
    let (order, looping, cycles) = composition_order(project);
    issues.extend(cycles);
    let transcripts = read_transcripts(project, base, &mut issues);
    for (id, asset) in &project.assets {
        issues.extend(source_issues(id, asset));
        if asset.fps.is_some() && !crate::sequence::is_sequence(&asset.path) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("/assets/{}/fps", pointer(id)),
                    format!("asset {id}: fps is only for an image sequence, and {} is one file", asset.path),
                )
                .hint("remove fps, or name the files of a sequence with %04d in the path, as in frames/shot_%04d.png"),
            );
        }
    }
    let mut env = Env {
        project,
        base,
        probe,
        media: BTreeMap::new(),
        luts: BTreeMap::new(),
        transcripts,
        track_ids: HashSet::new(),
        clip_ids: HashSet::new(),
        issues,
        broken: looping,
        broken_styles,
        quiet: false,
    };
    // Each composition on its own first, with its own params, so that its
    // problems are reported once and where they are.
    let mut compositions = BTreeMap::new();
    for id in order {
        if env.broken.contains(id) {
            continue;
        }
        let composition = &project.compositions[id];
        let prefix = format!("/compositions/{}", pointer(id));
        let before = env.issues.len();
        let resolved = resolve_tracks(
            &mut env,
            &composition.tracks,
            &prefix,
            Some(&composition.params),
        );
        for (t, track) in composition.tracks.iter().enumerate() {
            if track.duck.is_some() {
                env.issues.push(
                    Issue::new(
                        "invalid_value",
                        format!("{prefix}/tracks/{t}/duck"),
                        format!("track {}: tracks of a composition cannot duck", track.id),
                    )
                    .hint("duck the project track that plays the composition instead"),
                );
            }
        }
        let mut resolved = nested_timeline(output, resolved);
        resolved.markers = crate::marker::place(project, Some(id));
        resolved.note = composition.note.clone();
        if env.issues.len() == before && resolved.frames == 0 {
            env.issues.push(
                Issue::new(
                    "empty_composition",
                    format!("{prefix}/tracks"),
                    format!("composition {id} has no clips"),
                )
                .hint("add a track with at least one clip to it, or remove it"),
            );
        }
        match env.issues.len() == before {
            true => {
                compositions.insert(id.to_string(), resolved);
            }
            false => {
                env.broken.insert(id);
            }
        }
    }
    let mut tracks = resolve_tracks(&mut env, &project.tracks, "", None);
    let unused_assets: Vec<String> = project
        .assets
        .keys()
        .filter(|id| !env.media.contains_key(id.as_str()))
        .cloned()
        .collect();
    let used_styles: BTreeSet<&str> = project
        .clips()
        .filter_map(|(_, clip)| clip.text.as_ref()?.style.as_deref())
        .collect();
    let unused_styles: Vec<String> = project
        .styles
        .keys()
        .filter(|id| !used_styles.contains(id.as_str()))
        .cloned()
        .collect();
    let mut issues = env.issues;
    let mixing = mixing_issues(project);
    if mixing.is_empty() {
        for (resolved, track) in tracks.iter_mut().zip(&project.tracks) {
            resolved.duck = track.duck.as_ref().map(|duck| Duck {
                // A set: a track named twice must not count twice in the level.
                under: duck
                    .under
                    .iter()
                    .filter_map(|id| project.tracks.iter().position(|t| t.id == *id))
                    .collect::<std::collections::BTreeSet<usize>>()
                    .into_iter()
                    .collect(),
                amount_db: duck.amount_db,
                threshold_db: duck.threshold_db,
                attack: duck.attack,
                hold: duck.hold,
                release: duck.release,
            });
        }
    }
    issues.extend(mixing);

    let frames = tracks
        .iter()
        .filter_map(|track| track.clips.last())
        .map(|clip| clip.end_frame)
        .max()
        .unwrap_or(0);
    if issues.is_empty() && frames == 0 {
        issues.push(
            Issue::new("empty_timeline", "/tracks", "the project has no clips")
                .hint("add a track with at least one clip"),
        );
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    Ok(Timeline {
        width: output.width,
        height: output.height,
        fps: output.fps,
        sample_rate: output.sample_rate,
        background: match &output.background {
            project::Background::Color(color) => color.0,
            project::Background::Gradient(_) | project::Background::Transparent(_) => [0; 3],
        },
        background_gradient: match &output.background {
            project::Background::Gradient(gradient) => Some(gradient.clone()),
            _ => None,
        },
        transparent: matches!(output.background, project::Background::Transparent(_)),
        frames,
        tracks,
        limiter: output
            .limiter
            .clone()
            .or_else(|| output.loudness.map(|_| project::Limiter::default())),
        loudness: output.loudness,
        channels: output.channels,
        compositions,
        markers: crate::marker::place(project, None),
        note: project.note.clone(),
        metadata: project.metadata.clone(),
        check_ignore: project
            .check
            .as_ref()
            .map_or_else(Vec::new, |check| check.ignore.clone()),
        unused_assets,
        unused_styles,
    })
}

/// What resolving needs to know and remember across tracks.
struct Env<'p, 'f> {
    project: &'p Project,
    base: &'p Path,
    probe: &'f mut dyn FnMut(&Path) -> Result<MediaInfo, Unreadable>,
    /// What probing each asset gave; `None` when it could not be read.
    media: BTreeMap<&'p str, Option<MediaInfo>>,
    /// Each LUT file read, or the issue code and message reading it gave.
    luts: BTreeMap<PathBuf, Result<Arc<Cube>, (&'static str, String)>>,
    /// The transcript of each asset that names a readable one.
    transcripts: BTreeMap<&'p str, Arc<Transcript>>,
    track_ids: HashSet<&'p str>,
    clip_ids: HashSet<&'p str>,
    issues: Vec<Issue>,
    /// Compositions that have problems of their own, already reported.
    broken: BTreeSet<&'p str>,
    /// Styles that have problems of their own, already reported.
    broken_styles: BTreeSet<&'p str>,
    /// Set while a composition is resolved again for a clip that plays
    /// it: its ids were checked the first time.
    quiet: bool,
}

/// Resolves `tracks`, those of the project or of one composition, found
/// at JSON pointer `prefix`. Inside a composition, `params` holds the
/// values its text shows.
fn resolve_tracks<'p>(
    env: &mut Env<'p, '_>,
    tracks: &'p [project::Track],
    prefix: &str,
    params: Option<&BTreeMap<String, String>>,
) -> Vec<Track> {
    let project = env.project;
    let output = &project.output;
    let mut resolved_tracks = Vec::new();
    for (t, track) in tracks.iter().enumerate() {
        let track_path = format!("{prefix}/tracks/{t}");
        if !env.quiet && (track.id.is_empty() || !env.track_ids.insert(track.id.as_str())) {
            env.issues.push(
                Issue::new(
                    "duplicate_id",
                    format!("{track_path}/id"),
                    format!("track id {:?} is empty or already used", track.id),
                )
                .hint("give every track a unique id, those of compositions included"),
            );
        }

        if !env.quiet {
            env.issues.extend(audio_issues(
                track.audio.chain(),
                &format!("{track_path}/audio"),
                &format!("track {}", track.id),
                output.sample_rate,
            ));
        }
        let track_start = env.issues.len();
        let mut clips: Vec<(usize, Clip)> = Vec::new();
        for (c, clip) in track.clips.iter().enumerate() {
            let path = format!("{track_path}/clips/{c}");
            if let Some(resolved) = resolve_clip(env, track.kind, clip, &path, params) {
                clips.push((c, resolved));
            }
        }

        clips.sort_by_key(|(_, clip)| clip.start_frame);
        env.issues
            .extend(overlap_issues(&track_path, track, &clips, output.fps));
        // Only once every clip of the track resolved and none overlap.
        if env.issues.len() == track_start {
            env.issues
                .extend(transition_issues(&track_path, &mut clips, output.fps));
            env.issues.extend(crossfade_issues(
                &track_path,
                track.audio.crossfade,
                &clips,
                output.fps,
            ));
        }
        resolved_tracks.push(Track {
            id: track.id.clone(),
            kind: track.kind,
            clips: clips.into_iter().map(|(_, clip)| clip).collect(),
            duck: None,
            audio: track.audio.clone(),
            note: track.note.clone(),
            matte: false,
        });
    }
    let mut issues = link_mattes(tracks, &mut resolved_tracks, prefix);
    issues.extend(link_visualizers(tracks, &mut resolved_tracks, prefix));
    if !env.quiet {
        env.issues.extend(issues);
    }
    resolved_tracks
}

/// Validates one clip on a track of `kind`, found at JSON pointer `path`,
/// and resolves it; `None` when it has problems, every one reported.
fn resolve_clip<'p>(
    env: &mut Env<'p, '_>,
    kind: TrackKind,
    clip: &'p project::Clip,
    path: &str,
    params: Option<&BTreeMap<String, String>>,
) -> Option<Clip> {
    let project = env.project;
    let output = &project.output;
    let at = ClipAt { path, id: &clip.id };
    let before = env.issues.len();

    if !env.quiet && (clip.id.is_empty() || !env.clip_ids.insert(clip.id.as_str())) {
        env.issues.push(
            Issue::new(
                "duplicate_id",
                format!("{path}/id"),
                format!("clip id {:?} is empty or already used", clip.id),
            )
            .hint("give every clip a unique id across all tracks and compositions"),
        );
    }
    env.issues.extend(time_issues(clip, at));
    env.issues.extend(animation_issues(clip, at));
    env.issues.extend(speed_issue(clip, at));
    env.issues.extend(chroma_key_issue(clip, at));
    let lut = read_lut(env, clip, at);
    env.issues.extend(curve_issues(clip, at));
    env.issues.extend(audio_issues(
        clip.audio.chain(),
        &format!("{path}/audio"),
        &format!("clip {}", clip.id),
        output.sample_rate,
    ));
    env.issues.extend(fade_issues(clip, at));
    env.issues.extend(crop_issue(clip, at));
    env.issues.extend(shadow_issues(clip, at));
    env.issues.extend(mask_issues(clip, at));
    env.issues.extend(inapplicable_issues(clip, at));

    let start_frame = Time::from_secs_f64(clip.start).round_to_frame(output.fps);
    let end_frame = Time::from_secs_f64(clip.start + clip.duration).round_to_frame(output.fps);
    let source = if let Some(scene) = &clip.scene {
        if clip.composition.is_some()
            || clip.adjustment.is_some()
            || clip.asset.is_some()
            || clip.visualizer.is_some()
            || clip.text.is_some()
            || clip.shape.is_some()
        {
            env.issues.push(invalid_clip(clip, at.path));
            return None;
        }
        if kind != TrackKind::Video {
            env.issues
                .push(at.issue("missing_stream", "scene", "a scene requires a video track"));
        }
        env.issues.extend(super::validate::scene_issues(scene, at));
        Source::Scene(Box::new(super::SceneSource {
            environment: None,
            scene: scene.clone(),
            resources: Vec::new(),
            path: at.path.to_owned(),
        }))
    } else if let Some(id) = &clip.composition {
        let values = composition_params(env, clip, id, params, at, before)?;
        nested_source(env, kind, clip, id, &values, at, end_frame - start_frame)?
    } else if clip.adjustment.is_some() {
        adjustment_source(env, kind, clip, at)?
    } else if let Some(visualizer) = &clip.visualizer {
        if clip.asset.is_some() || clip.text.is_some() || clip.shape.is_some() {
            env.issues.push(invalid_clip(clip, at.path));
            return None;
        }
        env.issues
            .extend(visualizer_issues(visualizer, kind, at, output.sample_rate));
        Source::Visualizer(Visualizer {
            look: visualizer.clone(),
            hears: Hears::Mix,
        })
    } else {
        drawn_source(env, kind, clip, params, at, before)?
    };
    if env.issues.len() > before {
        return None;
    }
    if end_frame <= start_frame {
        let one_frame = output.fps.frame_time(1).as_secs_f64();
        env.issues.push(
            Issue::new(
                "too_short",
                format!("{path}/duration"),
                format!("clip {} is shorter than one output frame", clip.id),
            )
            .hint(format!("use a duration of at least {one_frame:.3}")),
        );
        return None;
    }
    // The project's motion blur where the clip has none of its own; no
    // picture setting counts on an audio track.
    let motion_blur = match kind {
        TrackKind::Video => (clip.motion_blur.as_ref())
            .or(output.motion_blur.as_ref())
            .filter(|blur| !blur.is_off())
            .cloned(),
        TrackKind::Audio => None,
    };
    let mut resolved = resolved_clip(clip, source, start_frame, end_frame, lut, output.fps);
    resolved.motion_blur = motion_blur;
    Some(resolved)
}

/// `clip` as it plays `source` from `start_frame` to `end_frame`.
fn resolved_clip(
    clip: &project::Clip,
    source: Source,
    start_frame: i64,
    end_frame: i64,
    lut: Option<Arc<Cube>>,
    fps: FrameRate,
) -> Clip {
    let frames_of = |seconds: f64| Time::from_secs_f64(seconds).round_to_frame(fps);
    Clip {
        id: clip.id.clone(),
        start_frame,
        end_frame,
        source,
        crop: clip.crop.clone(),
        fit: clip.fit,
        radius: clip.radius.clone(),
        scale: clip.scale.clone(),
        position: clip.position.clone(),
        anchor: clip.anchor.clone(),
        opacity: clip.opacity.clone(),
        rotation: clip.rotation.clone(),
        plane: clip.plane.clone(),
        // A shake that never moves anything costs nothing.
        shake: clip.shake.clone().filter(|shake| !shake.is_still()),
        motion_blur: None,
        mask: clip.mask.clone(),
        shadow: clip.shadow.clone(),
        grade: clip.grade.clone(),
        lut,
        effects: clip.effects.clone(),
        chroma_key: clip.chroma_key.clone(),
        luma_key: clip.luma_key.clone(),
        // Found once the whole timeline is resolved, by `link_mattes`.
        matte: None,
        blend: clip.blend,
        fade_in: frames_of(clip.fade_in),
        fade_out: frames_of(clip.fade_out),
        gain_db: clip.gain_db.clone(),
        audio: clip.audio.clone(),
        speed: clip.speed.clone(),
        pitch: clip.pitch,
        frames: clip.frames,
        transition: clip.transition.as_ref().map(|style| {
            let frames = frames_of(style.duration());
            Entering {
                style: style.clone(),
                before: frames / 2,
                after: frames - frames / 2,
            }
        }),
        lead_in: 0,
        lead_out: 0,
        note: clip.note.clone(),
    }
}

/// The LUT the clip's grade names, read once per file; `None`, with the
/// problem reported, when it cannot be used.
fn read_lut(env: &mut Env<'_, '_>, clip: &project::Clip, at: ClipAt) -> Option<Arc<Cube>> {
    let lut = clip.grade.lut.as_ref()?;
    if lut.path.trim().is_empty() {
        env.issues.push(
            at.issue(
                "lut_unreadable",
                "grade/lut/path",
                "grade lut path is empty",
            )
            .hint("set path to a .cube file, relative to the project file"),
        );
        return None;
    }
    let file = env.base.join(&lut.path);
    let read = env
        .luts
        .entry(file.clone())
        .or_insert_with(|| match std::fs::read(&file) {
            Err(error) => Err((
                "lut_unreadable",
                format!("cannot read {}: {error}", lut.path),
            )),
            Ok(bytes) => Cube::parse(&bytes).map(Arc::new).map_err(|error| {
                (
                    "invalid_lut",
                    format!("{} is not a usable .cube LUT: {error}", lut.path),
                )
            }),
        });
    match read {
        Ok(cube) => Some(cube.clone()),
        Err((code, message)) => {
            let hint = match *code {
                "lut_unreadable" => "paths are relative to the project file",
                _ => {
                    "use a .cube file with LUT_3D_SIZE (2 to 256) or LUT_1D_SIZE and one line of three numbers per entry"
                }
            };
            env.issues.push(
                at.issue(code, "grade/lut/path", message.as_str())
                    .hint(hint),
            );
            None
        }
    }
}

/// The issue for a clip that does not play exactly one thing.
fn invalid_clip(clip: &project::Clip, path: &str) -> Issue {
    Issue::new(
        "invalid_clip",
        path,
        format!(
            "clip {} needs exactly one of asset, text, shape, scene, visualizer, composition or adjustment",
            clip.id
        ),
    )
    .hint(r#"media: "asset": "<asset id>"; text: "text": {"content": "..."}; shape: "shape": {"size": [1, 0.2]}; visualizer: "visualizer": {"kind": "bars"}; composition: "composition": "<composition id>"; adjustment: "adjustment": {}"#)
}

/// The params composition `id` plays with for `clip`: its own values, then
/// the clip's over them. `None` when the clip or the composition has a
/// problem, the clip's reported here.
fn composition_params(
    env: &mut Env<'_, '_>,
    clip: &project::Clip,
    id: &str,
    params: Option<&BTreeMap<String, String>>,
    at: ClipAt,
    before: usize,
) -> Option<BTreeMap<String, String>> {
    if clip.asset.is_some()
        || clip.text.is_some()
        || clip.shape.is_some()
        || clip.visualizer.is_some()
        || clip.adjustment.is_some()
    {
        env.issues.push(invalid_clip(clip, at.path));
        return None;
    }
    let project = env.project;
    let Some(composition) = project.compositions.get(id) else {
        let known: Vec<&str> = project.compositions.keys().map(String::as_str).collect();
        env.issues.push(
            at.issue(
                "unknown_composition",
                "composition",
                format!("no composition named {id:?}"),
            )
            .hint(format!("known compositions: {}", listed(&known))),
        );
        return None;
    };
    // The composition's own values, then the clip's over them.
    let mut values = composition.params.clone();
    for (name, value) in &clip.params {
        let field = format!("params/{}", pointer(name));
        if !composition.params.contains_key(name) {
            let known: Vec<&str> = composition.params.keys().map(String::as_str).collect();
            env.issues.push(
                at.issue(
                    "unknown_param",
                    &field,
                    format!("composition {id} has no param named {name:?}"),
                )
                .hint(format!("its params: {}", listed(&known))),
            );
            continue;
        }
        // Inside a composition, a value can pass one of its
        // own params on.
        match filled(value, params) {
            Ok(value) => {
                values.insert(name.clone(), value);
            }
            Err(unknown) => env.issues.push(unknown_param(
                &format!("{}/{field}", at.path),
                &clip.id,
                &unknown,
                params,
            )),
        }
    }
    // A composition with problems of its own has reported them.
    if env.issues.len() > before || env.broken.contains(id) {
        return None;
    }
    Some(values)
}

/// Composition `id` as `clip` plays it with `values`, on a track of
/// `kind`, for `length` frames.
fn nested_source(
    env: &mut Env<'_, '_>,
    kind: TrackKind,
    clip: &project::Clip,
    id: &str,
    values: &BTreeMap<String, String>,
    at: ClipAt,
    length: i64,
) -> Option<Source> {
    let project = env.project;
    let output = &project.output;
    let outside = std::mem::take(&mut env.issues);
    let quiet = std::mem::replace(&mut env.quiet, true);
    let inside = resolve_tracks(env, &project.compositions[id].tracks, "", Some(values));
    env.quiet = quiet;
    let found = std::mem::replace(&mut env.issues, outside);
    if let Some(first) = found.first() {
        env.issues.push(
            at.issue(
                "invalid_value",
                "params",
                format!(
                    "composition {id} does not work with these params: {}",
                    first.message
                ),
            )
            .hint("the composition is valid with its own params, so one of these values breaks it"),
        );
        return None;
    }
    let nested = nested_timeline(output, inside);
    let all = nested.all_clips();
    let has_picture = all.iter().any(|(_, clip)| clip.shows_picture());
    let has_sound = all.iter().any(|(_, clip)| clip.plays_audio());
    let (kind_name, wanted, present) = match kind {
        TrackKind::Video => ("a video", "shows no picture", has_picture),
        TrackKind::Audio => ("an audio", "has no sound", has_sound),
    };
    if !present {
        env.issues.push(
            Issue::new(
                "missing_stream",
                format!("{}/composition", at.path),
                format!(
                    "clip {} is on {kind_name} track but composition {id} {wanted}",
                    clip.id
                ),
            )
            .hint("move the clip to another kind of track"),
        );
        return None;
    }
    let first = Time::from_secs_f64(clip.source_in).round_to_frame(output.fps);
    let seconds = |frames: i64| output.fps.frame_time(frames).as_secs_f64();
    if clip.looped {
        if kind == TrackKind::Audio || !has_picture {
            env.issues.push(
                at.issue(
                    "invalid_value",
                    "loop",
                    format!(
                        "loops composition {id}, but a looping clip plays no sound and this one shows no picture"
                    ),
                )
                .hint("remove loop; to repeat sound, place clips one after the other"),
            );
            return None;
        }
        if nested.frames <= 0 || first >= nested.frames {
            env.issues.push(
                at.issue(
                    "invalid_value",
                    "loop",
                    format!(
                        "starts its loop at {:.3}s, past the end of composition {id} ({:.3}s)",
                        clip.source_in,
                        seconds(nested.frames)
                    ),
                )
                .hint(format!("set in below {:.3}", seconds(nested.frames))),
            );
            return None;
        }
    } else if first + length > nested.frames {
        let fix = match nested.frames - first {
            left if left <= 0 => format!("set in below {:.3}", seconds(nested.frames)),
            left => format!("set duration to at most {:.3}", seconds(left)),
        };
        env.issues.push(
            Issue::new(
                "source_overrun",
                format!("{}/duration", at.path),
                format!(
                    "clip {} plays composition {id} up to {:.3}s but it lasts {:.3}s",
                    clip.id,
                    clip.source_in + clip.duration,
                    seconds(nested.frames)
                ),
            )
            .hint(fix),
        );
        return None;
    }
    Some(Source::Composition(Nested {
        id: id.to_string(),
        first,
        picture: has_picture && kind == TrackKind::Video,
        audio: has_sound && !clip.mute && !clip.looped,
        looped: clip.looped,
        fitted: false,
        sharp: false,
        timeline: Box::new(nested),
    }))
}

/// An adjustment clip's source, after checking it is only that and on a
/// video track.
fn adjustment_source(
    env: &mut Env<'_, '_>,
    kind: TrackKind,
    clip: &project::Clip,
    at: ClipAt,
) -> Option<Source> {
    if clip.asset.is_some()
        || clip.text.is_some()
        || clip.shape.is_some()
        || clip.visualizer.is_some()
    {
        env.issues.push(invalid_clip(clip, at.path));
        return None;
    }
    if kind != TrackKind::Video {
        env.issues.push(
            Issue::new(
                "missing_stream",
                format!("{}/adjustment", at.path),
                format!("clip {} is an adjustment clip on an audio track", clip.id),
            )
            .hint("move it to a video track, above the clips it should change"),
        );
    }
    Some(Source::Adjustment)
}

/// The source of a clip that plays an asset, text or a shape, its
/// problems reported.
fn drawn_source<'p>(
    env: &mut Env<'p, '_>,
    kind: TrackKind,
    clip: &'p project::Clip,
    params: Option<&BTreeMap<String, String>>,
    at: ClipAt,
    before: usize,
) -> Option<Source> {
    let text = filled_text(env, clip, params, at);
    match (&clip.asset, text, &clip.shape) {
        (Some(asset), None, None) => media_source(env, kind, clip, asset, at, before),
        (None, None, Some(shape)) => {
            if kind != TrackKind::Video {
                env.issues.push(
                    Issue::new(
                        "missing_stream",
                        format!("{}/shape", at.path),
                        format!("clip {} is a shape on an audio track", clip.id),
                    )
                    .hint("move it to a video track"),
                );
            }
            env.issues.extend(shape_issues(shape, at));
            Some(Source::Shape(shape.clone()))
        }
        (None, Some(mut text), None) => {
            if kind != TrackKind::Video {
                env.issues.push(
                    Issue::new(
                        "missing_stream",
                        format!("{}/text", at.path),
                        format!("clip {} is text on an audio track", clip.id),
                    )
                    .hint("move it to a video track"),
                );
            }
            env.issues.extend(text_issues(&text, clip, at));
            let named = |font: &str| match crate::timeline::font_is_path(font, env.base) {
                true => Font::File(env.base.join(font)),
                false => Font::Named {
                    query: font.to_string(),
                    dirs: crate::timeline::font_dirs(env.project, env.base),
                    found: None,
                },
            };
            let font = text.font.as_deref().map(named);
            let word_fonts: Vec<Option<Font>> = match text.has_word_fonts() {
                true => text
                    .words
                    .iter()
                    .map(|word| word.font.as_deref().map(named))
                    .collect(),
                false => Vec::new(),
            };
            let fields = std::iter::once(("text/font".to_string(), &font)).chain(
                word_fonts
                    .iter()
                    .enumerate()
                    .map(|(index, font)| (format!("text/words/{index}/font"), font)),
            );
            for (field, font) in fields {
                if let Some(Font::File(missing)) = font
                    .as_ref()
                    .filter(|font| matches!(font, Font::File(file) if !file.is_file()))
                {
                    env.issues.push(
                        at.issue(
                            "font_unreadable",
                            &field,
                            format!("no font file at {}", missing.display()),
                        )
                        .hint(super::validate::FONT_HINT),
                    );
                }
            }
            // Everything after this reads the words as `content`.
            if text.content.is_empty() {
                text.content = text.shown().into_owned();
            }
            Some(Source::Text {
                text,
                font,
                word_fonts,
            })
        }
        _ => {
            env.issues.push(invalid_clip(clip, at.path));
            None
        }
    }
}

/// The clip's text, if it has any, with the params of whoever plays its
/// composition filled in and the fields of its style where it has none.
fn filled_text(
    env: &mut Env<'_, '_>,
    clip: &project::Clip,
    params: Option<&BTreeMap<String, String>>,
    at: ClipAt,
) -> Option<Text> {
    let project = env.project;
    let issues = &mut env.issues;
    // Text inside a composition shows the params of whoever plays it.
    let mut text = clip.text.clone()?;
    if let Some(name) = &text.style {
        match project.styles.get(name) {
            Some(style) if !env.broken_styles.contains(name.as_str()) => {
                text.apply_style(style);
            }
            // Its problems are reported where it is defined.
            Some(_) => {}
            None => {
                let known: Vec<&str> = project.styles.keys().map(String::as_str).collect();
                issues.push(
                    at.issue(
                        "unknown_style",
                        "text/style",
                        format!("no style named {name:?}"),
                    )
                    .hint(format!(
                        "known styles: {}; define one in the project's styles (add_style)",
                        listed(&known)
                    )),
                );
            }
        }
    }
    for (name, words) in [
        ("content", Some(&mut text.content)),
        ("highlight", text.highlight.as_mut()),
    ] {
        let Some(words) = words else { continue };
        match filled(words, params) {
            Ok(with) => *words = with,
            Err(unknown) => issues.push(unknown_param(
                &format!("{}/text/{name}", at.path),
                &clip.id,
                &unknown,
                params,
            )),
        }
    }
    for (index, word) in text.words.iter_mut().enumerate() {
        match filled(&word.text, params) {
            Ok(with) => word.text = with,
            Err(unknown) => issues.push(unknown_param(
                &format!("{}/text/words/{index}/text", at.path),
                &clip.id,
                &unknown,
                params,
            )),
        }
    }
    Some(text)
}

/// Asset `asset_id` as `clip` plays it on a track of `kind`, probed once
/// per asset. `None` when it or the clip has a problem.
/// What is wrong with where `asset`'s file comes from: an address that
/// cannot be fetched, a `sha256` that is no digest, or no file at all.
fn source_issues(id: &str, asset: &project::Asset) -> Vec<Issue> {
    let at = |field: &str| format!("/assets/{}/{field}", pointer(id));
    let mut found = Vec::new();
    if let Some(url) = &asset.url {
        if let Some(why) = crate::remote::refused(url) {
            found.push(
                Issue::new("invalid_url", at("url"), format!("asset {id}: {why}"))
                    .hint("give an https:// address, or remove url and give the file's path"),
            );
        }
    } else if asset.path.is_empty() {
        found.push(
            Issue::new(
                "invalid_value",
                at("path"),
                format!("asset {id} has no path"),
            )
            .hint("give the file's path, relative to the project file, or a url to fetch it from"),
        );
    }
    if let Some(sha) = &asset.sha256
        && !crate::sha256::is_digest(sha)
    {
        found.push(
            Issue::new(
                "invalid_value",
                at("sha256"),
                format!("asset {id}: sha256 is not 64 hex digits"),
            )
            .hint("copy the sha256 `dukcut fetch` prints, or remove it"),
        );
    }
    found
}

fn media_source<'p>(
    env: &mut Env<'p, '_>,
    kind: TrackKind,
    clip: &project::Clip,
    asset_id: &'p str,
    at: ClipAt,
    before: usize,
) -> Option<Source> {
    let project = env.project;
    let Some(asset) = project.assets.get(asset_id) else {
        let known: Vec<&str> = project.assets.keys().map(String::as_str).collect();
        env.issues.push(
            at.issue(
                "unknown_asset",
                "asset",
                format!("no asset named {asset_id:?}"),
            )
            .hint(format!(
                "known assets: {}",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )),
        );
        return None;
    };
    // Not downloaded yet: said once, by the first clip that plays it. An
    // asset no clip plays may wait, so that one can be added by url, then
    // fetched, then used.
    if asset.path.is_empty() {
        if let Some(url) = &asset.url
            && !env.media.contains_key(asset_id)
            && crate::remote::refused(url).is_none()
        {
            env.issues.push(
                Issue::new(
                    "asset_not_fetched",
                    format!("/assets/{}/url", pointer(asset_id)),
                    format!(
                        "asset {asset_id} has not been downloaded from {}",
                        crate::remote::redact(url)
                    ),
                )
                .hint("run `dukcut fetch` on the project file: it downloads the file and writes its path"),
            );
        }
        env.media.insert(asset_id, None);
        return None;
    }
    let asset_path = env.base.join(&asset.path);
    let info = env
        .media
        .entry(asset_id)
        .or_insert_with(|| match (env.probe)(&asset_path) {
            // A sequence plays at its own rate, or the project's.
            Ok(info) => Some(info.at_rate(asset.fps.unwrap_or(project.output.fps))),
            Err(error) => {
                env.issues.push(
                    Issue::new(
                        error.code.unwrap_or("asset_unreadable"),
                        format!("/assets/{}/path", pointer(asset_id)),
                        format!("cannot read {}: {}", asset.path, error.message),
                    )
                    .hint(
                        error
                            .hint
                            .unwrap_or_else(|| "paths are relative to the project file".into()),
                    ),
                );
                None
            }
        });
    let info = info.as_ref()?;

    let (wanted, present) = match kind {
        TrackKind::Video => ("video", info.video.is_some()),
        TrackKind::Audio => ("audio", info.audio.is_some()),
    };
    if !present {
        env.issues.push(
            Issue::new(
                "missing_stream",
                format!("{}/asset", at.path),
                format!(
                    "clip {} is on a {wanted} track but asset {asset_id} has no {wanted}",
                    clip.id
                ),
            )
            .hint(format!(
                "move the clip to another kind of track or use an asset with {wanted}"
            )),
        );
    }
    if env.issues.len() > before {
        return None;
    }
    let picked = match picked_sound(clip, asset_id, info, at) {
        Ok(picked) => picked,
        Err(issue) => {
            env.issues.push(*issue);
            return None;
        }
    };
    let one_frame = project.output.fps.frame_time(1).as_secs_f64();
    if let Some(issue) = match clip.looped {
        true => loop_issue(clip, asset_id, info, kind, at),
        false => overrun_issue(clip, asset_id, info, one_frame, at),
    } {
        env.issues.push(issue);
        return None;
    }
    Some(Source::Media(Media {
        asset: asset_id.to_string(),
        path: asset_path,
        source_in: Time::from_secs_f64(clip.source_in),
        source_duration: info.duration,
        picture: info
            .video
            .as_ref()
            .filter(|_| kind == TrackKind::Video)
            .map(|v| (v.width, v.height)),
        still: info.still,
        turned: info
            .video
            .as_ref()
            .map_or((0, false), |v| (v.rotation, v.mirrored)),
        rotation_ignored: info.video.as_ref().is_some_and(|v| v.rotation_ignored),
        variable_frame_rate: info.video.as_ref().is_some_and(|v| v.variable_frame_rate),
        alpha: info.video.as_ref().is_some_and(|v| v.alpha),
        alpha_undecodable: info.video.as_ref().is_some_and(|v| v.alpha_undecodable),
        // A freeze frame is silent, and so is a loop.
        audio: info.audio.is_some()
            && !clip.mute
            && !clip.looped
            && clip.speed != Animated::Fixed(0.0),
        looped: clip.looped,
        rate: info
            .sequence
            .as_ref()
            .and(info.video.as_ref())
            .map(|v| v.fps),
        has_sound: info.audio.is_some(),
        stream: clip.audio.stream,
        pick: picked,
        sound: info
            .audio_stream(clip.audio.stream)
            .map(|stream| crate::timeline::SoundShape {
                channels: stream.channels,
                layout: stream.layout.clone(),
                streams: info.audio_stream_count(),
            }),
        transcript: env.transcripts.get(asset_id).cloned(),
        fingerprint: asset
            .fingerprint
            .as_ref()
            .map(|print| format!("{} {}", print.size, print.ends)),
    }))
}

/// The channels, from 0, of the audio stream `clip` plays that its
/// `audio.channels` picks, when it picks them; or the problem with its
/// `audio.stream` or `audio.channels` for the asset `info` describes.
fn picked_sound(
    clip: &project::Clip,
    asset_id: &str,
    info: &MediaInfo,
    at: ClipAt,
) -> Result<Option<[usize; 2]>, Box<Issue>> {
    let streams = || {
        let all: Vec<&crate::AudioStreamInfo> = match info.audio_streams.is_empty() {
            true => info.audio.iter().collect(),
            false => info.audio_streams.iter().collect(),
        };
        all.iter()
            .map(|stream| {
                format!(
                    "{} ({} {})",
                    stream.stream,
                    stream.codec,
                    stream
                        .layout
                        .clone()
                        .unwrap_or_else(|| format!("{} channels", stream.channels))
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let Some(stream) = info.audio_stream(clip.audio.stream) else {
        return match clip.audio.stream {
            None => Ok(None),
            Some(number) => Err(Box::new(
                at.issue(
                    "unknown_stream",
                    "audio/stream",
                    format!("asset {asset_id} has no audio stream {number}"),
                )
                .hint(match info.audio.is_some() {
                    true => format!("its audio streams, numbered from 1: {}", streams()),
                    false => "it has no sound; leave audio.stream out".into(),
                }),
            )),
        };
    };
    let Some(wanted) = clip.audio.channels.picked() else {
        return Ok(None);
    };
    let has = match stream.channel_names.is_empty() {
        true => format!(
            "it has {} channels, which the file does not name: pick them by number, 1 to {}",
            stream.channels, stream.channels
        ),
        false => format!(
            "it has {} channels ({}: {}), numbered from 1",
            stream.channels,
            stream.layout.as_deref().unwrap_or("unnamed"),
            stream.channel_names.join(", ")
        ),
    };
    let mut pick = [0; 2];
    for (side, channel) in wanted.into_iter().enumerate() {
        let found = match channel {
            project::SourceChannel::Number(number) => (1..=stream.channels)
                .contains(&number)
                .then(|| number as usize - 1),
            project::SourceChannel::Name(name) => name.find(&stream.channel_names),
        };
        let Some(found) = found else {
            return Err(Box::new(
                at.issue(
                    "unknown_channel",
                    "audio/channels",
                    format!(
                        "asset {asset_id} has no channel {}{}",
                        channel.name(),
                        match clip.audio.stream {
                            Some(number) => format!(" in its audio stream {number}"),
                            None => String::new(),
                        }
                    ),
                )
                .hint(has),
            ));
        };
        pick[side] = found;
    }
    Ok(Some(pick))
}

/// Reads the transcript every asset names, used or not, reporting those
/// that cannot be read or are not transcripts.
fn read_transcripts<'p>(
    project: &'p Project,
    base: &Path,
    issues: &mut Vec<Issue>,
) -> BTreeMap<&'p str, Arc<Transcript>> {
    let mut read: BTreeMap<PathBuf, Result<Arc<Transcript>, (&'static str, String)>> =
        BTreeMap::new();
    let mut transcripts = BTreeMap::new();
    for (id, asset) in &project.assets {
        let Some(name) = &asset.transcript else {
            continue;
        };
        let at = format!("/assets/{}/transcript", pointer(id));
        if name.trim().is_empty() {
            issues.push(
                Issue::new("transcript_unreadable", at, format!("asset {id}: transcript path is empty"))
                    .hint("set it to a file `dukcut transcribe` wrote, relative to the project file, or remove it"),
            );
            continue;
        }
        let file = base.join(name);
        let result =
            read.entry(file.clone())
                .or_insert_with(|| match std::fs::read_to_string(&file) {
                    Err(error) => Err((
                        "transcript_unreadable",
                        format!("cannot read {name}: {error}"),
                    )),
                    Ok(text) => Transcript::parse(&text)
                        .map(Arc::new)
                        .map_err(|error| ("invalid_transcript", format!("{name}: {error}"))),
                });
        match result {
            Ok(transcript) => {
                transcripts.insert(id.as_str(), transcript.clone());
            }
            Err((code, message)) => {
                let hint = match *code {
                    "transcript_unreadable" => {
                        "paths are relative to the project file; make one with `dukcut transcribe <media>`"
                    }
                    _ => {
                        "convert it with `dukcut transcribe <media> --import <file>`, which reads whisper.cpp and OpenAI Whisper JSON, .srt and .vtt"
                    }
                };
                issues.push(Issue::new(code, at, format!("asset {id}: {message}")).hint(hint));
            }
        }
    }
    transcripts
}

/// The timeline of a composition: the output's format around its tracks.
fn nested_timeline(output: &project::Output, tracks: Vec<Track>) -> Timeline {
    Timeline {
        width: output.width,
        height: output.height,
        fps: output.fps,
        sample_rate: output.sample_rate,
        background: [0; 3],
        background_gradient: None,
        transparent: false,
        frames: tracks
            .iter()
            .filter_map(|track| track.clips.last())
            .map(|clip| clip.end_frame)
            .max()
            .unwrap_or(0),
        tracks,
        limiter: None,
        loudness: None,
        channels: project::AudioLayout::Stereo,
        compositions: BTreeMap::new(),
        markers: Vec::new(),
        note: None,
        metadata: None,
        check_ignore: Vec::new(),
        unused_assets: Vec::new(),
        unused_styles: Vec::new(),
    }
}

/// `text` with every `${name}` replaced by its value in `params`, or the
/// first name that has none. Outside a composition nothing is replaced.
fn filled(text: &str, params: Option<&BTreeMap<String, String>>) -> Result<String, String> {
    let Some(params) = params else {
        return Ok(text.to_string());
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("${") {
        let Some(length) = rest[open..].find('}') else {
            break;
        };
        let name = &rest[open + 2..open + length];
        let value = params.get(name).ok_or_else(|| name.to_string())?;
        out.push_str(&rest[..open]);
        out.push_str(value);
        rest = &rest[open + length + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn unknown_param(
    path: &str,
    clip: &str,
    name: &str,
    params: Option<&BTreeMap<String, String>>,
) -> Issue {
    let known: Vec<&str> = params
        .into_iter()
        .flat_map(|params| params.keys().map(String::as_str))
        .collect();
    Issue::new(
        "unknown_param",
        path,
        format!("clip {clip}: ${{{name}}} names no param of its composition"),
    )
    .hint(format!(
        "declare it in the composition's params; it has: {}",
        listed(&known)
    ))
}

/// `a, b, c`, or `none`.
fn listed(names: &[&str]) -> String {
    match names.is_empty() {
        true => "none".into(),
        false => names.join(", "),
    }
}

/// Compositions in an order that has each after the ones it plays, and
/// those that play themselves, directly or through others, with the
/// problem that makes.
fn composition_order(project: &Project) -> (Vec<&str>, BTreeSet<&str>, Vec<Issue>) {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        Open,
        Done,
    }
    fn visit<'p>(
        project: &'p Project,
        id: &'p str,
        states: &mut BTreeMap<&'p str, State>,
        order: &mut Vec<&'p str>,
        looping: &mut BTreeSet<&'p str>,
        issues: &mut Vec<Issue>,
    ) {
        states.insert(id, State::Open);
        let composition = &project.compositions[id];
        for (t, track) in composition.tracks.iter().enumerate() {
            for (c, clip) in track.clips.iter().enumerate() {
                let Some((played, _)) = clip
                    .composition
                    .as_ref()
                    .and_then(|played| project.compositions.get_key_value(played))
                else {
                    continue;
                };
                match states.get(played.as_str()) {
                    None => visit(project, played, states, order, looping, issues),
                    Some(State::Done) => {}
                    Some(State::Open) => {
                        looping.insert(id);
                        issues.push(
                            Issue::new(
                                "composition_cycle",
                                format!(
                                    "/compositions/{}/tracks/{t}/clips/{c}/composition",
                                    pointer(id)
                                ),
                                format!(
                                    "clip {} plays composition {played}, which plays composition {id} in turn",
                                    clip.id
                                ),
                            )
                            .hint("a composition cannot contain itself; remove this clip or play another composition"),
                        );
                    }
                }
            }
        }
        states.insert(id, State::Done);
        order.push(id);
    }
    let (mut states, mut order, mut looping, mut issues) =
        (BTreeMap::new(), Vec::new(), BTreeSet::new(), Vec::new());
    for id in project.compositions.keys() {
        if !states.contains_key(id.as_str()) {
            visit(
                project,
                id,
                &mut states,
                &mut order,
                &mut looping,
                &mut issues,
            );
        }
    }
    // Whatever plays a composition in a loop never ends either.
    loop {
        let more: Vec<&str> = order
            .iter()
            .copied()
            .filter(|id| !looping.contains(id))
            .filter(|id| {
                project.compositions[*id]
                    .tracks
                    .iter()
                    .flat_map(|track| &track.clips)
                    .filter_map(|clip| clip.composition.as_deref())
                    .any(|played| looping.contains(played))
            })
            .collect();
        if more.is_empty() {
            break;
        }
        looping.extend(more);
    }
    (order, looping, issues)
}
