//! `reframe`: where the frame of a variant (or of the project's own
//! canvas) sits over the footage, chosen by the engine to keep the subject
//! in it, written as the variant's `focus` keys or the clips' `position`
//! keys.

use super::motion::top_level;
use super::punch::{fine, key_time};
use super::{Context, EditError};
use crate::motion::{Behaviour, Reframe, ReframePath, ReframeRequest, thin};
use crate::project::{Animated, Ease, Fit, Key, Project, VariantFit};

/// What `reframe` was asked for.
pub(super) struct Ask<'a> {
    pub variant: Option<&'a str>,
    pub clips: Option<&'a [String]>,
    pub track: Option<&'a str>,
    pub smooth: f64,
}

/// `reframe`.
pub(super) fn reframe(
    project: &mut Project,
    context: &dyn Context,
    ask: &Ask,
    notes: &mut Vec<String>,
) -> Result<(), EditError> {
    let request = request(project, ask)?;
    let plan = context
        .reframe(project, &request)
        .map_err(|message| {
            EditError::new(message).hint(
                "`dukcut reframe` shows the plan without writing it; reframe footage clips of the project's own timeline",
            )
        })?;
    write(project, &plan, ask.variant)?;
    notes.extend(described(&plan, ask.variant));
    Ok(())
}

/// The request for the engine, with what was asked checked.
pub(crate) fn request(project: &Project, ask: &Ask) -> Result<ReframeRequest, EditError> {
    if !(ask.smooth.is_finite() && (0.0..=1.0).contains(&ask.smooth)) {
        return Err(EditError::new(format!(
            "smooth is {}, must be from 0 to 1",
            ask.smooth
        ))
        .hint("0 follows the subject closely, 1 holds each framing as long as it can; 0.5 by default"));
    }
    if let Some(name) = ask.variant {
        let variant = crate::timeline::variant::find(project, name).map_err(|issue| {
            let mut error = EditError::new(issue.message);
            error.hint = issue.hint;
            error
        })?;
        if variant.fit == VariantFit::Contain {
            return Err(EditError::new(format!(
                "variant {name} shows the whole picture (`fit: contain`): there is no crop to place"
            ))
            .hint("reframe a variant with `fit: cover`, the default"));
        }
    }
    if ask.clips.is_some() && ask.track.is_some() {
        return Err(EditError::new("give `clips` or `track`, not both"));
    }
    let clips = match (ask.clips, ask.track) {
        (Some(clips), _) => {
            if clips.is_empty() {
                return Err(EditError::new("clips is empty")
                    .hint("leave it out to reframe every footage clip"));
            }
            for id in clips {
                top_level(project, id, "reframe")?;
            }
            clips.to_vec()
        }
        (None, Some(track)) => {
            let found = project
                .tracks
                .iter()
                .find(|t| t.id == track)
                .ok_or_else(|| {
                    EditError::new(format!("no track {track:?} on the project's own timeline"))
                })?;
            let ids: Vec<String> = found
                .clips
                .iter()
                .filter(|clip| clip.asset.is_some())
                .map(|clip| clip.id.clone())
                .collect();
            if ids.is_empty() {
                return Err(EditError::new(format!("track {track} plays no footage")));
            }
            ids
        }
        (None, None) => Vec::new(),
    };
    Ok(ReframeRequest {
        variant: ask.variant.map(str::to_string),
        clips,
        smooth: ask.smooth,
    })
}

/// A value on every frame as few keys: one fixed value where it holds.
fn keyed(project: &Project, path: &ReframePath) -> Animated<[f64; 2]> {
    let fps = project.output.fps;
    let values: Vec<Vec<f64>> = path.values.iter().map(|v| v.to_vec()).collect();
    let flat = values.iter().all(|v| {
        (v[0] - values[0][0]).abs() <= path.tolerance[0]
            && (v[1] - values[0][1]).abs() <= path.tolerance[1]
    });
    let value = |i: usize| [fine(values[i][0]), fine(values[i][1])];
    if flat || values.len() == 1 {
        return Animated::Fixed(value(0));
    }
    Animated::Keys(
        thin(&path.times, &values, &path.tolerance)
            .into_iter()
            .map(|i| Key {
                t: key_time(fps, path.origin, path.frames[i]),
                v: value(i),
                ease: Ease::default(),
            })
            .collect(),
    )
}

/// Writes the plan: the variant's `focus`, or each clip's `position`.
fn write(project: &mut Project, plan: &Reframe, variant: Option<&str>) -> Result<(), EditError> {
    let written: Vec<(Option<String>, Animated<[f64; 2]>)> = plan
        .paths
        .iter()
        .filter(|path| !path.frames.is_empty())
        .map(|path| (path.clip.clone(), keyed(project, path)))
        .collect();
    for id in &plan.covered {
        super::lookup::clip_mut(project, id)?.fit = Fit::Cover;
    }
    for (clip, animated) in written {
        match (clip, variant) {
            (None, Some(name)) => {
                project
                    .variants
                    .get_mut(name)
                    .expect("checked before")
                    .focus = animated;
            }
            (Some(id), _) => super::lookup::clip_mut(project, &id)?.position = animated,
            (None, None) => unreachable!("a focus without a variant"),
        }
    }
    Ok(())
}

/// The notes: per shot what the frame does, then the shots to look at.
pub(crate) fn described(plan: &Reframe, variant: Option<&str>) -> Vec<String> {
    let mut notes = Vec::new();
    let what = match variant {
        Some(name) => format!("variant {name}'s focus"),
        None => "the clips' position".to_string(),
    };
    notes.push(format!(
        "reframe: {} shot{} written as {what}{}",
        plan.shots.len(),
        if plan.shots.len() == 1 { "" } else { "s" },
        if plan.cached {
            " (the analysis was kept from before)"
        } else {
            ""
        }
    ));
    for shot in &plan.shots {
        let first = shot.path.first().map_or([0.5, 0.5], |key| key.at);
        let doing = match shot.behaviour {
            Behaviour::Locked => format!("locked at x {:.2}", first[0]),
            Behaviour::Pan | Behaviour::Cut => {
                let count = |n: usize, word: &str| match n {
                    0 => None,
                    1 => Some(format!("1 {word}")),
                    n => Some(format!("{n} {word}s")),
                };
                let moves: Vec<String> = [count(shot.pans, "pan"), count(shot.cuts, "cut")]
                    .into_iter()
                    .flatten()
                    .collect();
                format!("holds, with {}", moves.join(" and "))
            }
            Behaviour::Centred => "centred: no clear subject".to_string(),
        };
        notes.push(format!(
            "reframe: clip {} {:.3}-{:.3}: {doing}; confidence {:.2}, subject inside on {:.0}% of frames{}",
            shot.clip,
            shot.start,
            shot.end,
            shot.confidence,
            shot.inside * 100.0,
            if shot.two { "; two subjects far apart" } else { "" }
        ));
    }
    let low: Vec<String> = plan
        .shots
        .iter()
        .filter(|shot| shot.low)
        .map(|shot| format!("{:.3}-{:.3}", shot.start, shot.end))
        .collect();
    if !low.is_empty() {
        let look = match variant {
            Some(name) => format!("`dukcut frame --variant {name} --at T`"),
            None => "`dukcut frame --at T`".to_string(),
        };
        notes.push(format!(
            "reframe: look at {} (low confidence): {look} or `dukcut reframe --sheet` shows them; set the framing by hand where it is wrong",
            low.join(", ")
        ));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Issue;
    use crate::beats::Rhythm;
    use crate::motion::ReframeShot;

    /// A frame that holds at a quarter of the picture, then cuts to three
    /// quarters at frame 30.
    struct Fake;

    impl Context for Fake {
        fn rhythm(&self, _: &str) -> Result<Rhythm, String> {
            unreachable!()
        }

        fn problems(&self, _: &Project) -> Vec<Issue> {
            Vec::new()
        }

        fn reframe(&self, _: &Project, request: &ReframeRequest) -> Result<Reframe, String> {
            assert_eq!(request.smooth, 0.8);
            let value = |frame: i64| if frame < 30 { 0.25 } else { 0.75 };
            Ok(Reframe {
                shots: vec![ReframeShot {
                    clip: "f".into(),
                    start: 0.0,
                    end: 2.0,
                    behaviour: Behaviour::Cut,
                    confidence: 0.2,
                    low: true,
                    inside: 1.0,
                    path: Vec::new(),
                    pans: 0,
                    cuts: 1,
                    two: true,
                }],
                paths: vec![ReframePath {
                    clip: None,
                    origin: 0,
                    frames: (0..60).collect(),
                    times: (0..60).map(|f| f as f64 / 30.0).collect(),
                    values: (0..60).map(|f| [value(f), 0.5]).collect(),
                    tolerance: [0.001, 0.001],
                }],
                ..Reframe::default()
            })
        }
    }

    fn run(project: &mut Project, op: &str) -> Result<Vec<String>, EditError> {
        let op: super::super::Op = serde_json::from_str(op).unwrap();
        let mut notes = Vec::new();
        super::super::apply_in(project, &op, &mut notes, &Fake)?;
        Ok(notes)
    }

    #[test]
    fn the_variants_focus_gets_keys_that_cut_on_the_frame_and_the_notes_say_where_to_look() {
        let mut project = Project::parse(
            r#"{"version": 1, "output": {"width": 1920, "height": 1080, "fps": 30},
                "assets": {"x": {"path": "x.mp4"}},
                "variants": {"vertical": {"width": 1080, "height": 1920},
                             "boxed": {"width": 1080, "height": 1080, "fit": "contain"}},
                "tracks": [{"id": "v1", "kind": "video", "clips": [{"id": "f", "asset": "x", "start": 0, "duration": 2}]}]}"#,
        )
        .unwrap();
        let notes = run(
            &mut project,
            r#"{"op": "reframe", "variant": "vertical", "smooth": 0.8}"#,
        )
        .unwrap();
        let Animated::Keys(keys) = &project.variants["vertical"].focus else {
            panic!("{:?}", project.variants["vertical"].focus)
        };
        let keys: Vec<(f64, f64)> = keys.iter().map(|k| (k.t, k.v[0])).collect();
        assert_eq!(
            keys,
            vec![(0.0, 0.25), (0.966666, 0.25), (1.0, 0.75), (1.966666, 0.75)]
        );
        assert!(
            notes[1].contains("holds, with 1 cut") && notes[1].contains("two subjects"),
            "{notes:?}"
        );
        assert!(notes[2].contains("look at 0.000-2.000"), "{notes:?}");
        for (op, says) in [
            (r#"{"op": "reframe", "variant": "boxed"}"#, "fit: contain"),
            (r#"{"op": "reframe", "variant": "square"}"#, "no variant"),
            (r#"{"op": "reframe", "smooth": 2}"#, "from 0 to 1"),
            (
                r#"{"op": "reframe", "clips": ["f"], "track": "v1"}"#,
                "not both",
            ),
        ] {
            let error = run(&mut project, op).unwrap_err();
            assert!(error.message.contains(says), "{}", error.message);
        }
    }
}
