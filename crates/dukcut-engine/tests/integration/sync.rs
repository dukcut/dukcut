//! Lining up two recordings of one scene by their sound: `dukcut sync`'s
//! measurement and the `sync` edit.
//!
//! The scene is a seeded mix of noise bursts, tones and clicks at
//! irregular times, like speech, defined at any instant; a second
//! recording of it starts at a known moment, runs at another clock if
//! asked, and is made to sound like a distant camera mic: another gain,
//! a low-pass, a short room echo and noise, at another sample rate.

use std::f64::consts::PI;
use std::path::Path;

use dukcut_core::edit::{self, Op};
use dukcut_core::project::Project;
use dukcut_engine::edits::Media;
use dukcut_engine::sync::align;

use crate::common::media::wav_at;
use crate::common::sound::pull;
use crate::common::{RATE, workspace};

/// A small seeded random number generator.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One sound of the scene.
struct Event {
    start: f64,
    length: f64,
    amplitude: f64,
    /// Partials: frequency and phase.
    partials: Vec<(f64, f64)>,
}

/// Sounds at irregular times from -5 s to 60 s, and a loud click at 6 s.
struct Scene(Vec<Event>);

impl Scene {
    fn new(seed: u64) -> Self {
        let mut random = Seeded(seed);
        let mut events = Vec::new();
        let mut at = -5.0;
        while at < 60.0 {
            let kind = random.next();
            let (length, amplitude, partials) = match kind {
                // A noise burst: many partials across the band.
                k if k < 0.45 => (
                    0.05 + 0.3 * random.next(),
                    0.15,
                    (0..10)
                        .map(|_| (200.0 + 3300.0 * random.next(), 2.0 * PI * random.next()))
                        .collect(),
                ),
                // A tone with two harmonics.
                k if k < 0.85 => {
                    let hz = 150.0 + 650.0 * random.next();
                    (
                        0.08 + 0.25 * random.next(),
                        0.2,
                        vec![(hz, 0.0), (2.0 * hz, 1.0), (3.0 * hz, 2.0)],
                    )
                }
                // A click.
                _ => (0.004, 0.4, vec![(1500.0 + 1500.0 * random.next(), 0.0)]),
            };
            events.push(Event {
                start: at,
                length,
                amplitude,
                partials,
            });
            at += length + 0.03 + 0.35 * random.next();
        }
        events.push(Event {
            start: 6.0,
            length: 0.003,
            amplitude: 1.8,
            partials: vec![(2000.0, 0.0)],
        });
        events.sort_by(|a, b| a.start.total_cmp(&b.start));
        Scene(events)
    }

    /// The scene's sound at `t` seconds.
    fn at(&self, t: f64) -> f64 {
        let first = self.0.partition_point(|event| event.start < t - 0.5);
        self.0[first..]
            .iter()
            .take_while(|event| event.start <= t)
            .filter(|event| t < event.start + event.length)
            .map(|event| {
                let into = t - event.start;
                // A quick rise and an exponential fall.
                let rise = (event.length / 4.0).min(0.003);
                let envelope = (into / rise).min(1.0) * (-3.0 * into / event.length).exp();
                let sum: f64 = (event.partials.iter())
                    .map(|(hz, phase)| (2.0 * PI * hz * t + phase).sin())
                    .sum();
                event.amplitude * envelope * sum / event.partials.len() as f64
            })
            .sum()
    }
}

/// A recording of `scene` from scene time `from`, `seconds` long, at
/// `rate` Hz, with a clock `ppm` millionths fast, as a clean close mic.
fn close(path: &Path, scene: &Scene, from: f64, seconds: f64, rate: u32, ppm: f64) {
    let pace = 1.0 + ppm * 1e-6;
    let sound = |t: f64| scene.at(from + t / pace);
    wav_at(path, rate, seconds, sound, sound);
}

/// [`close`], as a camera across the room hears it: half as loud, low-passed
/// at about 2.5 kHz, with a room echo and noise.
fn distant(path: &Path, scene: &Scene, from: f64, seconds: f64, rate: u32) {
    let count = (seconds * rate as f64) as usize;
    let dry: Vec<f64> = (0..count)
        .map(|n| scene.at(from + n as f64 / rate as f64))
        .collect();
    // Two one-pole low-passes.
    let k = 1.0 - (-2.0 * PI * 2500.0 / rate as f64).exp();
    let mut low = dry;
    for _ in 0..2 {
        let mut state = 0.0;
        for sample in &mut low {
            state += k * (*sample - state);
            *sample = state;
        }
    }
    // The direct sound and 120 echoes over a quarter of a second, fading.
    let mut random = Seeded(99);
    let echoes: Vec<(usize, f64)> = (0..120)
        .map(|_| {
            let delay = 0.002 + 0.25 * random.next();
            let gain = 0.35 * (random.next() - 0.5) * (-delay / 0.08).exp();
            ((delay * rate as f64) as usize, gain)
        })
        .collect();
    let mut wet = low.clone();
    for &(delay, gain) in &echoes {
        for n in delay..count {
            wet[n] += gain * low[n - delay];
        }
    }
    let out: Vec<f64> = wet
        .iter()
        .map(|sample| 0.5 * sample + 0.03 * (random.next() - 0.5))
        .collect();
    let at = |t: f64| out[((t * rate as f64) as usize).min(count - 1)];
    wav_at(path, rate, seconds, at, at);
}

#[test]
fn a_distant_echoing_recording_is_found_to_the_millisecond_and_a_stranger_is_not() {
    let dir = workspace("sync-found");
    let scene = Scene::new(7);
    let reference = dir.join("recorder.wav");
    close(&reference, &scene, 0.0, 10.0, 16_000, 0.0);
    // Starts 2.3457 s into the reference, and one 1.2345 s before it.
    let later = dir.join("later.wav");
    distant(&later, &scene, 2.3457, 6.0, 22_050);
    let earlier = dir.join("earlier.wav");
    distant(&earlier, &scene, -1.2345, 6.0, 11_025);
    let stranger = dir.join("stranger.wav");
    close(&stranger, &Scene::new(8), 0.0, 6.0, 16_000, 0.0);

    for (path, offset) in [(&later, 2.3457), (&earlier, -1.2345)] {
        let found = align(&reference, path).unwrap();
        assert!(
            (found.offset - offset).abs() < 0.001,
            "{} {found:?}",
            path.display()
        );
        assert!(found.confidence > 0.55, "{found:?}");
        assert_eq!(found.drift_ppm, None);
    }
    let found = align(&reference, &stranger).unwrap();
    assert!(found.confidence < 0.3, "{found:?}");
    // The features are kept beside the files.
    let (_, cached) = dukcut_engine::sync::features_cached(&reference).unwrap();
    assert!(cached);
}

#[test]
fn a_short_clip_is_found_in_a_long_recording_and_drift_is_measured() {
    let dir = workspace("sync-inside");
    let scene = Scene::new(11);
    let long = dir.join("long.wav");
    close(&long, &scene, 0.0, 30.0, 8_000, 0.0);
    let short = dir.join("short.wav");
    distant(&short, &scene, 21.5, 4.0, 16_000);
    let found = align(&long, &short).unwrap();
    assert!((found.offset - 21.5).abs() < 0.001, "{found:?}");
    assert!(found.confidence > 0.6, "{found:?}");
    assert!((found.overlap - 4.0).abs() < 0.01, "{found:?}");

    // 24 s at a clock 400 millionths fast: 9.6 ms apart by the end.
    let fast = dir.join("fast.wav");
    close(&fast, &scene, 3.0, 24.0, 8_000, 400.0);
    let found = align(&long, &fast).unwrap();
    let ppm = found.drift_ppm.expect("long enough for drift");
    assert!((ppm - 400.0).abs() < 20.0, "{found:?}");
    assert!((found.offset - 3.0).abs() < 0.001, "{found:?}");
}

fn project(dir: &Path, assets: &str, tracks: &str) -> (std::path::PathBuf, Project) {
    let path = dir.join("project.json");
    std::fs::write(
        &path,
        format!(
            r#"{{"version": 1, "output": {{"width": 64, "height": 36, "fps": 30}},
                "assets": {{{assets}}}, "tracks": [{tracks}]}}"#
        ),
    )
    .unwrap();
    let project = dukcut_engine::read(&path).unwrap();
    (path, project)
}

fn op(json: &str) -> Op {
    serde_json::from_str(json).unwrap()
}

/// The output sample of the loudest moment of the mix with only `heard`.
fn loudest(project: &Project, path: &Path, heard: &str) -> usize {
    let mut alone = project.clone();
    for track in &mut alone.tracks {
        for clip in &mut track.clips {
            clip.mute = clip.id != heard;
        }
    }
    let timeline = dukcut_engine::resolve(&alone, path).unwrap();
    let mixed = pull(&timeline, 0);
    (0..mixed.len() / 2)
        .max_by(|a, b| mixed[2 * a].abs().total_cmp(&mixed[2 * b].abs()))
        .unwrap()
}

#[test]
fn sync_moves_the_camera_so_its_click_plays_with_the_recorders_and_refuses_a_stranger() {
    let dir = workspace("sync-edit");
    let scene = Scene::new(21);
    // The recorder from scene time 1, the camera from 3.2101: the loud
    // click at 6 s is 5 s into one and 2.7899 s into the other.
    close(&dir.join("recorder.wav"), &scene, 1.0, 8.0, 16_000, 0.0);
    distant(&dir.join("camera.wav"), &scene, 3.2101, 5.0, 22_050);
    close(
        &dir.join("other.wav"),
        &Scene::new(22),
        0.0,
        5.0,
        16_000,
        0.0,
    );
    let (path, original) = project(
        &dir,
        r#""recorder": {"path": "recorder.wav"}, "camera": {"path": "camera.wav"},
           "other": {"path": "other.wav"}"#,
        r#"{"id": "camera", "kind": "audio", "clips": [
               {"id": "cam", "asset": "camera", "start": 0, "duration": 5}]},
           {"id": "sound", "kind": "audio", "clips": [
               {"id": "rec", "asset": "recorder", "start": 0.5, "duration": 8}]}"#,
    );
    let media = Media::new(&path);

    let mut project = original.clone();
    let mut notes = Vec::new();
    let sync =
        op(r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec", "mute": "others"}"#);
    edit::apply_in(&mut project, &sync, &mut notes, &media).unwrap();
    let cam = project.clip_mut("cam").unwrap().clone();
    // On a frame, the rest of the 2.2101 s in its `in`.
    assert!(cam.mute);
    assert!(
        (cam.start * 30.0 - (cam.start * 30.0).round()).abs() < 1e-4,
        "{cam:?}"
    );
    let lands = cam.start - cam.source_in + 2.7899;
    assert!((lands - 5.5).abs() < 0.001, "{cam:?} {notes:?}");
    assert!(notes[0].starts_with("cam: starts 2.21"), "{notes:?}");
    assert!(notes[0].contains("confidence"), "{notes:?}");
    // Heard through the mixer: the click on the same frame, within a
    // millisecond.
    let (heard_rec, heard_cam) = (
        loudest(&project, &path, "rec"),
        loudest(&project, &path, "cam"),
    );
    assert!(
        heard_rec.abs_diff(heard_cam) <= RATE as usize / 1000,
        "{heard_rec} {heard_cam}"
    );
    assert_eq!(
        heard_rec * 30 / RATE as usize,
        heard_cam * 30 / RATE as usize
    );
    dukcut_engine::resolve(&project, &path).unwrap();

    // Kept in place, the camera plays from further in instead.
    let mut kept = original.clone();
    kept.clip_mut("cam").unwrap().start = 3.0;
    let sync = op(r#"{"op": "sync", "clips": ["rec", "cam"], "adjust": "in"}"#);
    edit::apply_in(&mut kept, &sync, &mut Vec::new(), &media).unwrap();
    let cam = kept.clip_mut("cam").unwrap().clone();
    assert_eq!(cam.start, 3.0);
    assert!(
        (cam.start - cam.source_in + 2.7899 - 5.5).abs() < 0.001,
        "{cam:?}"
    );

    // Not the same scene: refused, unless forced.
    let mut strange = original.clone();
    strange.clip_mut("cam").unwrap().asset = Some("other".into());
    let sync = op(r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec"}"#);
    let error = edit::apply_in(&mut strange.clone(), &sync, &mut Vec::new(), &media).unwrap_err();
    assert!(error.message.contains("confidence"), "{error:?}");
    assert!(error.hint.unwrap().contains("force"));
    let forced =
        op(r#"{"op": "sync", "clips": ["cam", "rec"], "reference": "rec", "force": true}"#);
    edit::apply_in(&mut strange, &forced, &mut Vec::new(), &media).unwrap();
}

#[test]
fn every_piece_of_a_cut_camera_gets_its_stretch_of_the_recorder() {
    let dir = workspace("sync-asset");
    let scene = Scene::new(31);
    close(&dir.join("recorder.wav"), &scene, 0.0, 9.0, 16_000, 0.0);
    distant(&dir.join("camera.wav"), &scene, 1.5, 7.0, 16_000);
    // Two pieces of the camera left by a cut, the second from 4 s in.
    let (path, mut project) = project(
        &dir,
        r#""recorder": {"path": "recorder.wav"}, "camera": {"path": "camera.wav"}"#,
        r#"{"id": "camera", "kind": "audio", "clips": [
               {"id": "a", "asset": "camera", "start": 0, "duration": 2},
               {"id": "b", "asset": "camera", "start": 2, "in": 4, "duration": 3}]},
           {"id": "sound", "kind": "audio", "clips": []}"#,
    );
    let mut notes = Vec::new();
    let sync = op(
        r#"{"op": "sync", "asset": "camera", "with": "recorder", "track": "sound", "mute": "reference"}"#,
    );
    edit::apply_in(&mut project, &sync, &mut notes, &Media::new(&path)).unwrap();
    let sound = &project.tracks[1].clips;
    assert_eq!(sound.len(), 2, "{notes:?}");
    for (piece, companion) in project.tracks[0].clips.iter().zip(sound) {
        assert!(piece.mute);
        assert_eq!(
            (companion.start, companion.duration),
            (piece.start, piece.duration)
        );
        // The camera's `in` is the recorder's 1.5 s later.
        assert!(
            (companion.source_in - piece.source_in - 1.5).abs() < 0.001,
            "{companion:?}"
        );
    }
    assert_eq!(sound[0].id, "a_recorder");
    dukcut_engine::resolve(&project, &path).unwrap();
}
