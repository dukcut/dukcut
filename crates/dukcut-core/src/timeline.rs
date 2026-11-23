//! Turns a [`Project`] into a validated, frame-aligned [`Timeline`].

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::project::{self, Project};
use crate::{Fit, FrameRate, MediaInfo, Time, TrackKind};

/// A problem in a project, addressed so an agent can fix it without guessing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Issue {
    /// Stable machine-readable identifier.
    pub code: &'static str,
    /// JSON pointer to the offending value.
    pub path: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Issue {
    pub fn new(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Issue {
            code,
            path: path.into(),
            message: message.into(),
            hint: None,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// A project that passed validation, with clip edges snapped to output frames.
#[derive(Clone, Debug)]
pub struct Timeline {
    pub width: u32,
    pub height: u32,
    pub fps: FrameRate,
    pub sample_rate: u32,
    /// R'G'B'.
    pub background: [u8; 3],
    /// Total length in output frames.
    pub frames: i64,
    pub tracks: Vec<Track>,
}

impl Timeline {
    pub fn duration(&self) -> Time {
        self.fps.frame_time(self.frames)
    }

    pub fn clip_count(&self) -> usize {
        self.tracks.iter().map(|track| track.clips.len()).sum()
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    /// Sorted by start, never overlapping.
    pub clips: Vec<Clip>,
}

impl Track {
    /// The clip covering output frame `frame`, if any.
    pub fn clip_at(&self, frame: i64) -> Option<(usize, &Clip)> {
        let index = self.clips.partition_point(|clip| clip.end_frame <= frame);
        self.clips
            .get(index)
            .filter(|clip| clip.start_frame <= frame)
            .map(|clip| (index, clip))
    }
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub id: String,
    /// Id of the asset the clip plays.
    pub asset: String,
    pub path: PathBuf,
    /// Total length of the asset.
    pub source_duration: Time,
    /// First output frame the clip covers.
    pub start_frame: i64,
    /// One past the last output frame the clip covers.
    pub end_frame: i64,
    /// Source time shown at `start_frame`.
    pub source_in: Time,
    /// Source picture size, when the clip is drawn.
    pub picture: Option<(u32, u32)>,
    /// Whether the clip contributes sound.
    pub audio: bool,
    pub fit: Fit,
    pub scale: f32,
    pub position: [f32; 2],
    pub opacity: f32,
    /// Linear gain.
    pub gain: f32,
}

/// Validates `project` and resolves it against its media.
///
/// `base` is the directory asset paths are relative to. `probe` inspects one
/// media file; it is called once per asset that a clip uses. Every problem
/// found is reported, not just the first.
pub fn resolve(
    project: &Project,
    base: &Path,
    probe: &mut dyn FnMut(&Path) -> Result<MediaInfo, String>,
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

    let mut media: BTreeMap<&str, Option<MediaInfo>> = BTreeMap::new();
    let mut track_ids = HashSet::new();
    let mut clip_ids = HashSet::new();
    let mut tracks = Vec::new();
    let one_frame = output.fps.frame_time(1).as_secs_f64();

    for (t, track) in project.tracks.iter().enumerate() {
        let track_path = format!("/tracks/{t}");
        if track.id.is_empty() || !track_ids.insert(track.id.as_str()) {
            issues.push(
                Issue::new(
                    "duplicate_id",
                    format!("{track_path}/id"),
                    format!("track id {:?} is empty or already used", track.id),
                )
                .hint("give every track a unique id"),
            );
        }

        let mut clips: Vec<(usize, Clip)> = Vec::new();
        for (c, clip) in track.clips.iter().enumerate() {
            let path = format!("{track_path}/clips/{c}");
            let before = issues.len();

            if clip.id.is_empty() || !clip_ids.insert(clip.id.as_str()) {
                issues.push(
                    Issue::new(
                        "duplicate_id",
                        format!("{path}/id"),
                        format!("clip id {:?} is empty or already used", clip.id),
                    )
                    .hint("give every clip a unique id across all tracks"),
                );
            }
            for (name, value, min) in [
                ("start", clip.start, 0.0),
                ("in", clip.source_in, 0.0),
                ("duration", clip.duration, f64::MIN_POSITIVE),
            ] {
                if !value.is_finite() || value < min {
                    let bound = if min > 0.0 {
                        "greater than 0"
                    } else {
                        "0 or greater"
                    };
                    issues.push(Issue::new(
                        "invalid_time",
                        format!("{path}/{name}"),
                        format!("clip {}: {name} is {value}, must be {bound}", clip.id),
                    ));
                }
            }
            if !(0.0..=1.0).contains(&clip.opacity) {
                issues.push(Issue::new(
                    "invalid_value",
                    format!("{path}/opacity"),
                    format!(
                        "clip {}: opacity is {}, must be between 0 and 1",
                        clip.id, clip.opacity
                    ),
                ));
            }
            if !clip.scale.is_finite() || clip.scale <= 0.0 {
                issues.push(Issue::new(
                    "invalid_value",
                    format!("{path}/scale"),
                    format!(
                        "clip {}: scale is {}, must be greater than 0",
                        clip.id, clip.scale
                    ),
                ));
            }
            if !clip.gain_db.is_finite() || !clip.position.iter().all(|v| v.is_finite()) {
                issues.push(Issue::new(
                    "invalid_value",
                    path.clone(),
                    format!("clip {}: gain_db and position must be finite", clip.id),
                ));
            }

            let Some(asset) = project.assets.get(&clip.asset) else {
                let known: Vec<&str> = project.assets.keys().map(String::as_str).collect();
                issues.push(
                    Issue::new(
                        "unknown_asset",
                        format!("{path}/asset"),
                        format!("clip {}: no asset named {:?}", clip.id, clip.asset),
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
                continue;
            };
            let asset_path = base.join(&asset.path);
            let info =
                media
                    .entry(clip.asset.as_str())
                    .or_insert_with(|| match probe(&asset_path) {
                        Ok(info) => Some(info),
                        Err(error) => {
                            issues.push(
                                Issue::new(
                                    "asset_unreadable",
                                    format!("/assets/{}/path", clip.asset),
                                    format!("cannot read {}: {error}", asset.path),
                                )
                                .hint("paths are relative to the project file"),
                            );
                            None
                        }
                    });
            let Some(info) = info else { continue };

            let (wanted, present) = match track.kind {
                TrackKind::Video => ("video", info.video.is_some()),
                TrackKind::Audio => ("audio", info.audio.is_some()),
            };
            if !present {
                issues.push(
                    Issue::new(
                        "missing_stream",
                        format!("{path}/asset"),
                        format!(
                            "clip {} is on a {wanted} track but asset {} has no {wanted}",
                            clip.id, clip.asset
                        ),
                    )
                    .hint(format!(
                        "move the clip to another kind of track or use an asset with {wanted}"
                    )),
                );
            }
            if issues.len() > before {
                continue;
            }

            let available = info.duration.as_secs_f64();
            if clip.source_in + clip.duration > available + one_frame {
                let fix = if clip.source_in < available {
                    format!("set duration to at most {:.3}", available - clip.source_in)
                } else {
                    format!("set in below {available:.3}")
                };
                issues.push(
                    Issue::new(
                        "source_overrun",
                        format!("{path}/duration"),
                        format!(
                            "clip {} reads asset {} up to {:.3}s but it lasts {available:.3}s",
                            clip.id,
                            clip.asset,
                            clip.source_in + clip.duration
                        ),
                    )
                    .hint(fix),
                );
                continue;
            }

            let start_frame = Time::from_secs_f64(clip.start).round_to_frame(output.fps);
            let end_frame =
                Time::from_secs_f64(clip.start + clip.duration).round_to_frame(output.fps);
            if end_frame <= start_frame {
                issues.push(
                    Issue::new(
                        "too_short",
                        format!("{path}/duration"),
                        format!("clip {} is shorter than one output frame", clip.id),
                    )
                    .hint(format!("use a duration of at least {one_frame:.3}")),
                );
                continue;
            }
            clips.push((
                c,
                Clip {
                    id: clip.id.clone(),
                    asset: clip.asset.clone(),
                    path: asset_path,
                    source_duration: info.duration,
                    start_frame,
                    end_frame,
                    source_in: Time::from_secs_f64(clip.source_in),
                    picture: info
                        .video
                        .as_ref()
                        .filter(|_| track.kind == TrackKind::Video)
                        .map(|v| (v.width, v.height)),
                    audio: info.audio.is_some() && !clip.mute,
                    fit: clip.fit,
                    scale: clip.scale as f32,
                    position: [clip.position[0] as f32, clip.position[1] as f32],
                    opacity: clip.opacity as f32,
                    gain: 10f32.powf(clip.gain_db as f32 / 20.0),
                },
            ));
        }

        clips.sort_by_key(|(_, clip)| clip.start_frame);
        for pair in clips.windows(2) {
            let ((_, earlier), (c, later)) = (&pair[0], &pair[1]);
            if later.start_frame < earlier.end_frame {
                let free_at = output.fps.frame_time(earlier.end_frame).as_secs_f64();
                issues.push(
                    Issue::new(
                        "overlap",
                        format!("{track_path}/clips/{c}/start"),
                        format!(
                            "clip {} starts before clip {} ends on track {}",
                            later.id, earlier.id, track.id
                        ),
                    )
                    .hint(format!(
                        "start it at {free_at:.3} or later, or move it to another track"
                    )),
                );
            }
        }
        tracks.push(Track {
            id: track.id.clone(),
            kind: track.kind,
            clips: clips.into_iter().map(|(_, clip)| clip).collect(),
        });
    }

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
        background: output.background.0,
        frames,
        tracks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioStreamInfo, VideoStreamInfo};

    fn media(seconds: f64, video: bool, audio: bool) -> MediaInfo {
        MediaInfo {
            duration: Time::from_secs_f64(seconds),
            video: video.then(|| VideoStreamInfo {
                codec: "h264".into(),
                width: 1280,
                height: 720,
                fps: FrameRate::new(30, 1),
                pixel_format: "yuv420p".into(),
            }),
            audio: audio.then(|| AudioStreamInfo {
                codec: "aac".into(),
                sample_rate: 48_000,
                channels: 2,
            }),
        }
    }

    /// `a.mp4` has 10 s of video and audio, `music.mp3` 60 s of audio only.
    fn check(tracks: &str) -> Result<Timeline, Vec<Issue>> {
        let json = format!(
            r#"{{"version": 1,
                "output": {{"width": 1920, "height": 1080, "fps": 30}},
                "assets": {{"a": {{"path": "a.mp4"}}, "music": {{"path": "music.mp3"}}, "gone": {{"path": "gone.mp4"}}}},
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
        assert_eq!(video.clips[1].path, Path::new("/proj/a.mp4"));
        assert_eq!(video.clips[1].picture, Some((1280, 720)));
        assert!(!video.clips[0].audio && video.clips[1].audio);
        assert_eq!(video.clip_at(74).unwrap().1.id, "c1");
        assert_eq!(video.clip_at(75).unwrap().1.id, "c2");
        assert!(video.clip_at(165).is_none());

        let music = &timeline.tracks[1].clips[0];
        assert_eq!(music.picture, None);
        assert!((music.gain - 0.501).abs() < 0.001);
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
}
