//! A project's variants: the project changed by a variant's `ops`, then
//! resolved as usual and drawn whole into the variant's canvas as one clip
//! that plays it the way a clip plays a composition.
//!
//! Because the variant is an ordinary [`Timeline`] around the project's
//! own, every command that takes a timeline (render, frames, sheets,
//! check, describe) works on it as it is, and the piece cache, the sound
//! key and `changed_frames` see everything it changes.

use crate::edit::{self, Op};
use crate::project::{self, Animated, ClipAudio, Effects, Frames, Grade, Pitch, Project, Variant};
use crate::timeline::{Clip, Duck, Issue, Nested, Source, Timeline, Track};
use crate::{Fit, TrackKind};

/// The id of the track, and of its clip, that shows the project's picture
/// in a variant; the name of the composition that clip plays.
pub const FITTED: &str = "variant";

/// Where the variant `name` is defined.
fn at(name: &str) -> String {
    format!("/variants/{}", super::pointer(name))
}

/// The variant `name` of `project`, or an issue that lists the variants
/// there are.
pub fn find<'p>(project: &'p Project, name: &str) -> Result<&'p Variant, Issue> {
    project.variants.get(name).ok_or_else(|| {
        let names: Vec<&str> = project.variants.keys().map(String::as_str).collect();
        let hint = match names.is_empty() {
            true => "the project has no variants; add one under \"variants\", e.g. \
                     {\"vertical\": {\"width\": 1080, \"height\": 1920}}"
                .to_string(),
            false => format!("the variants are {}", names.join(", ")),
        };
        Issue::new(
            "unknown_variant",
            "/variants",
            format!("there is no variant {name:?}"),
        )
        .hint(hint)
    })
}

/// The project as the variant `name` changes it, to resolve: its `ops`
/// applied in order with `context`, its frame rate and background set,
/// and its variants left out. The canvas keeps the project's own size;
/// [`fit`] puts it into the variant's.
pub fn project(
    project: &Project,
    name: &str,
    context: &dyn edit::Context,
) -> Result<Project, Vec<Issue>> {
    let variant = find(project, name).map_err(|issue| vec![issue])?;
    let at = at(name);
    let mut issues = Vec::new();
    for (field, value) in [("width", variant.width), ("height", variant.height)] {
        if value == 0 || value % 2 != 0 || value > 8192 {
            issues.push(
                Issue::new(
                    "invalid_size",
                    format!("{at}/{field}"),
                    format!("variant {name}: {field} is {value}"),
                )
                .hint("use an even number between 2 and 8192"),
            );
        }
    }
    let focuses: Vec<(String, [f64; 2])> = match &variant.focus {
        Animated::Fixed(focus) => vec![(format!("{at}/focus"), *focus)],
        Animated::Keys(keys) => keys
            .iter()
            .enumerate()
            .map(|(index, key)| (format!("{at}/focus/{index}/v"), key.v))
            .collect(),
    };
    for (path, focus) in focuses {
        for (axis, value) in ["x", "y"].iter().zip(focus) {
            if !(0.0..=1.0).contains(&value) {
                issues.push(
                    Issue::new(
                        "invalid_value",
                        path.clone(),
                        format!("variant {name}: focus {axis} is {value}"),
                    )
                    .hint(
                        "use [x, y] fractions of the picture from 0 to 1; [0.5, 0.5] is its middle",
                    ),
                );
            }
        }
    }
    if let Animated::Keys(keys) = &variant.focus
        && (keys.is_empty() || keys.windows(2).any(|pair| pair[1].t < pair[0].t))
    {
        issues.push(
            Issue::new(
                "invalid_value",
                format!("{at}/focus"),
                format!("variant {name}: focus keyframes must be at least one, in time order"),
            )
            .hint("give [x, y], or keyframes {\"t\": seconds, \"v\": [x, y]} in increasing t"),
        );
    }
    let mut changed = project.clone();
    changed.variants.clear();
    for (index, value) in variant.ops.iter().enumerate() {
        let path = format!("{at}/ops/{index}");
        let op: Op = match serde_json::from_value(value.clone()) {
            Ok(op) => op,
            Err(error) => {
                issues.push(
                    Issue::new(
                        "invalid_ops",
                        path,
                        format!("variant {name}: operation {index}: {error}"),
                    )
                    .hint("`dukcut schema --ops` lists the operations and their fields"),
                );
                continue;
            }
        };
        if let Err(error) = edit::apply_in(&mut changed, &op, &mut Vec::new(), context) {
            let mut issue = Issue::new(
                "edit_failed",
                path,
                format!("variant {name}: operation {index}: {}", error.message),
            );
            issue.hint = error.hint;
            issues.push(issue);
        }
    }
    for (index, id) in variant.overlay.iter().enumerate() {
        if !changed.tracks.iter().any(|track| track.id == *id) {
            issues.push(
                Issue::new(
                    "unknown_track",
                    format!("{at}/overlay/{index}"),
                    format!("variant {name}: overlay names track {id:?}, which the project does not have"),
                )
                .hint(format!(
                    "the tracks are {}",
                    changed
                        .tracks
                        .iter()
                        .map(|track| track.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            );
        }
    }
    if !issues.is_empty() {
        return Err(issues);
    }
    if let Some(fps) = variant.fps {
        changed.output.fps = fps;
    }
    if let Some(background) = &variant.background {
        changed.output.background = background.clone();
    }
    Ok(changed)
}

/// Problems that resolving the variant's project found in what the
/// variant sets itself (its rate and background), pointed at the variant.
pub fn own_issues(name: &str, issues: Vec<Issue>) -> Vec<Issue> {
    let at = at(name);
    issues
        .into_iter()
        .map(|mut issue| {
            for field in ["fps", "background"] {
                let output = format!("/output/{field}");
                if let Some(rest) = issue.path.strip_prefix(&output) {
                    issue.path = format!("{at}/{field}{rest}");
                }
            }
            issue
        })
        .collect()
}

/// The variant's timeline: `timeline` (the resolved [`project`] of the
/// variant) drawn whole into the variant's canvas by one clip on a track
/// at the bottom, as `fit` and `focus` say, with the tracks named in
/// `overlay` drawn over it at the variant's size. Every track of
/// `timeline` stays, above that one, for its sound; those that are not
/// overlaid show nothing there.
///
/// `sharp` draws the project for the size the fit shows it at (see
/// [`Nested::sharp`]).
pub fn fit(timeline: Timeline, variant: &Variant, sharp: bool) -> Timeline {
    let overlaid = |track: &Track| variant.overlay.contains(&track.id);
    // The picture: the project's own tracks, those drawn on top left empty.
    let mut picture = timeline.clone();
    picture.compositions.clear();
    picture.markers.clear();
    picture.metadata = None;
    for track in &mut picture.tracks {
        if overlaid(track) {
            track.clips.clear();
        }
    }
    let source = (timeline.width as f64, timeline.height as f64);
    let canvas = (variant.width as f64, variant.height as f64);
    let fit = match variant.fit {
        project::VariantFit::Cover => Fit::Cover,
        project::VariantFit::Contain => Fit::Contain,
    };
    // With cover the picture is larger than the canvas along one side;
    // it moves so that `focus` stays in view, from one edge to the other.
    // The focus moves the picture by as much at every moment, so its
    // keyframes are the position's, each value moved alike.
    let position = match variant.fit {
        project::VariantFit::Contain => Animated::Fixed([0.0, 0.0]),
        project::VariantFit::Cover => {
            let k = (canvas.0 / source.0).max(canvas.1 / source.1);
            let along = |size: f64, room: f64, focus: f64| {
                let over = size * k - room;
                match over > 1e-9 {
                    true => (1.0 - 2.0 * focus) * over / room,
                    false => 0.0,
                }
            };
            let placed = |focus: [f64; 2]| {
                [
                    along(source.0, canvas.0, focus[0]),
                    along(source.1, canvas.1, focus[1]),
                ]
            };
            match &variant.focus {
                Animated::Fixed(focus) => Animated::Fixed(placed(*focus)),
                Animated::Keys(keys) => Animated::Keys(
                    keys.iter()
                        .map(|key| project::Key {
                            t: key.t,
                            v: placed(key.v),
                            ease: key.ease,
                        })
                        .collect(),
                ),
            }
        }
    };
    let frames = timeline.frames;
    let shows = Clip {
        id: FITTED.into(),
        start_frame: 0,
        end_frame: frames,
        source: Source::Composition(Nested {
            id: FITTED.into(),
            timeline: Box::new(picture),
            first: 0,
            picture: true,
            audio: false,
            looped: false,
            fitted: true,
            sharp,
        }),
        crop: None,
        fit,
        radius: Animated::Fixed(0.0),
        scale: Animated::Fixed(crate::project::Scale::Uniform(1.0)),
        position,
        anchor: Animated::Fixed([0.0, 0.0]),
        opacity: Animated::Fixed(1.0),
        rotation: Animated::Fixed(0.0),
        plane: None,
        shake: None,
        motion_blur: None,
        mask: None,
        shadow: None,
        grade: Grade::default(),
        lut: None,
        effects: Effects::default(),
        chroma_key: None,
        luma_key: None,
        matte: None,
        blend: project::BlendMode::Normal,
        fade_in: 0,
        fade_out: 0,
        gain_db: Animated::Fixed(0.0),
        audio: ClipAudio::default(),
        speed: Animated::Fixed(1.0),
        pitch: Pitch::default(),
        frames: Frames::default(),
        transition: None,
        lead_in: 0,
        lead_out: 0,
        note: None,
    };
    let mut tracks = vec![Track {
        id: FITTED.into(),
        kind: TrackKind::Video,
        clips: vec![shows],
        duck: None,
        audio: Default::default(),
        note: None,
        matte: false,
    }];
    for mut track in timeline.tracks {
        if !overlaid(&track) {
            silence_picture(&mut track);
        }
        // One track more beneath them all.
        track.duck = track.duck.map(|duck| Duck {
            under: duck.under.iter().map(|index| index + 1).collect(),
            ..duck
        });
        for matte in track
            .clips
            .iter_mut()
            .filter_map(|clip| clip.matte.as_mut())
        {
            matte.track += 1;
        }
        tracks.push(track);
    }
    // Tracks moved up one and clips that only showed a picture are gone:
    // a visualizer finds what it hears again by id.
    super::relink_visualizers(&mut tracks);
    Timeline {
        width: variant.width,
        height: variant.height,
        tracks,
        ..timeline
    }
}

/// Leaves only the sound of a track: clips that draw nothing but a
/// picture go, the others keep their sound and show nothing.
fn silence_picture(track: &mut Track) {
    let mut kept: Vec<Clip> = Vec::with_capacity(track.clips.len());
    let mut dropped = false;
    for mut clip in std::mem::take(&mut track.clips) {
        match &mut clip.source {
            Source::Text { .. }
            | Source::Scene(_)
            | Source::Shape(_)
            | Source::Visualizer(_)
            | Source::Adjustment => {
                // A transition into or out of it has nothing to go to.
                if let Some(before) = kept.last_mut().filter(|_| clip.transition.is_some()) {
                    before.lead_out = 0;
                }
                dropped = true;
                continue;
            }
            Source::Media(media) => media.picture = None,
            Source::Composition(nested) => nested.picture = false,
        }
        if std::mem::take(&mut dropped) {
            clip.transition = None;
            clip.lead_in = 0;
        }
        kept.push(clip);
    }
    track.clips = kept;
}
