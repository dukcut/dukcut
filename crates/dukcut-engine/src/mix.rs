//! The timeline's sound as it is heard: tracks mixed and ducked, brought to
//! the loudness target, then limited.
//!
//! Ducking and the limiter have memory, and both look ahead; the
//! denoisers, filters, gates, compressors, delays and reverbs of clips and
//! tracks have memory too. So that a
//! stretch of the timeline sounds the same whether it is rendered on its own
//! or as part of the whole, the mix always starts from the beginning of the
//! timeline when any of them is used, and plays on past the end of what is
//! asked for. Without them, it starts at the frame asked for, as it always
//! has.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

use anyhow::Result;
use dukcut_core::Timeline;
use dukcut_core::project::AudioLayout;

use crate::compose::Mixer;
use crate::dynamics::{Ducker, Limiter, LoudnessMeter, amplitude};

/// The tracks mixed and ducked, frame after frame.
struct Chain<'a> {
    mixer: Mixer<'a>,
    /// The next frame to mix.
    frame: i64,
    /// For each track, its ducker and the tracks that drive it.
    duckers: Vec<Option<(Ducker, &'a [usize])>>,
    /// How many samples the mix runs behind the trigger tracks, so ducking
    /// can start before they do: the longest attack.
    lead: usize,
    /// Each track's last `lead` samples, when anything ducks.
    delayed: Vec<VecDeque<[f32; 2]>>,
    /// Each track's energy in each frame mixed, before ducking, when
    /// asked for (see [`Master::record_tracks`]).
    energy: Option<BTreeMap<i64, Vec<TrackEnergy>>>,
    /// The one track whose sound goes into the mix, ducked as it is
    /// heard; every track when `None`.
    solo: Option<usize>,
    /// The sound is delivered in one channel: each sample of the mix is
    /// half the sum of its left and right, on both sides.
    mono: bool,
}

/// One track's sound during one frame, before ducking and everything done
/// to the whole mix.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrackEnergy {
    /// Sums of the squares of its left and right samples.
    pub squares: [f64; 2],
    /// Samples in each channel.
    pub samples: usize,
}

impl<'a> Chain<'a> {
    fn new(timeline: &'a Timeline, frame: i64) -> Self {
        let rate = timeline.sample_rate;
        let lead = timeline
            .tracks
            .iter()
            .filter_map(|track| track.duck.as_ref())
            .map(|duck| (duck.attack * rate as f64).round() as usize)
            .max();
        let ducks = lead.is_some();
        let lead = lead.unwrap_or(0);
        Chain {
            mixer: Mixer::new(timeline),
            frame,
            duckers: timeline
                .tracks
                .iter()
                .map(|track| {
                    let duck = track.duck.as_ref()?;
                    Some((Ducker::new(rate, duck, lead), duck.under.as_slice()))
                })
                .collect(),
            lead,
            delayed: match ducks {
                true => timeline
                    .tracks
                    .iter()
                    .map(|_| VecDeque::from(vec![[0.0; 2]; lead]))
                    .collect(),
                false => Vec::new(),
            },
            energy: None,
            solo: None,
            mono: timeline.channels == AudioLayout::Mono,
        }
    }

    /// Mixes the next frame and appends it to `out`. With ducking it comes
    /// out `lead` samples late, the first ones standing for silence. For a
    /// mono output both sides are summed here, so loudness, the limiter
    /// and everything that listens to the mix hear what is delivered.
    fn next(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let start = out.len();
        self.next_stereo(out)?;
        if self.mono {
            for pair in out[start..].as_chunks_mut::<2>().0 {
                let sum = (pair[0] + pair[1]) * 0.5;
                *pair = [sum, sum];
            }
        }
        Ok(())
    }

    fn next_stereo(&mut self, out: &mut Vec<f32>) -> Result<()> {
        let buses = self.mixer.tracks(self.frame)?;
        if let Some(energy) = &mut self.energy {
            let each = buses
                .iter()
                .map(|bus| {
                    let mut squares = [0f64; 2];
                    for pair in bus.as_chunks::<2>().0 {
                        squares[0] += (pair[0] as f64).powi(2);
                        squares[1] += (pair[1] as f64).powi(2);
                    }
                    TrackEnergy {
                        squares,
                        samples: bus.len() / 2,
                    }
                })
                .collect();
            energy.insert(self.frame, each);
        }
        self.frame += 1;
        let count = buses.first().map_or(0, |bus| bus.len() / 2);
        let start = out.len();
        out.resize(start + count * 2, 0.0);
        let mix = out[start..].as_chunks_mut::<2>().0;
        if self.delayed.is_empty() {
            for (track, bus) in buses.iter().enumerate() {
                if self.solo.is_some_and(|solo| solo != track) {
                    continue;
                }
                for (out, heard) in mix.iter_mut().zip(bus.as_chunks::<2>().0) {
                    out[0] += heard[0];
                    out[1] += heard[1];
                }
            }
            return Ok(());
        }
        let sample = |track: usize, n: usize| [buses[track][2 * n], buses[track][2 * n + 1]];
        for (n, out) in mix.iter_mut().enumerate() {
            for (track, (ducker, delayed)) in
                self.duckers.iter_mut().zip(&mut self.delayed).enumerate()
            {
                // Triggers are heard before their own ducking, so tracks
                // can duck under each other without feeding back.
                let gain = match ducker {
                    Some((ducker, under)) => ducker.step(under.iter().fold([0.0; 2], |sum, &u| {
                        let [left, right] = sample(u, n);
                        [sum[0] + left, sum[1] + right]
                    })),
                    None => 1.0,
                };
                delayed.push_back(sample(track, n));
                let [left, right] = delayed.pop_front().unwrap_or_default();
                if self.solo.is_some_and(|solo| solo != track) {
                    continue;
                }
                out[0] += left * gain;
                out[1] += right * gain;
            }
        }
        Ok(())
    }
}

/// Samples in the timeline from its start to the start of `frame`.
pub(crate) fn frame_start(timeline: &Timeline, frame: i64) -> i64 {
    timeline
        .fps
        .frame_time(frame)
        .sample_index(timeline.sample_rate)
}

/// Integrated loudness of the timeline's mix, ducking included but before
/// any normalization or limiting, in LUFS. `None` when it is silent.
pub fn measure(timeline: &Timeline) -> Result<Option<f64>> {
    let mut chain = Chain::new(timeline, 0);
    let mut meter = LoudnessMeter::of(timeline);
    let mut skip = chain.lead * 2;
    let mut left = frame_start(timeline, timeline.frames) as usize * 2;
    let mut buffer = Vec::new();
    while left > 0 {
        buffer.clear();
        chain.next(&mut buffer)?;
        let dropped = skip.min(buffer.len());
        skip -= dropped;
        let heard = &buffer[dropped..];
        let heard = &heard[..left.min(heard.len())];
        left -= heard.len();
        meter.push(heard);
    }
    Ok(meter.integrated())
}

/// The most the gain may go past plain normalization, in dB, to make up
/// for what the limiter takes away. Beyond it the limiter would flatten the
/// peaks audibly; the mix stays under its target instead.
pub const MOST_PUSH_DB: f64 = 3.0;
/// Close enough to the target, in LU.
const CLOSE_LU: f64 = 0.05;
/// Measures of the mix with the gain found so far, at most.
const ROUNDS: usize = 3;

/// How the mix is brought to its loudness target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Normalization {
    /// Integrated loudness of the mix before the gain, in LUFS.
    pub before: f64,
    /// The gain, in dB.
    pub gain_db: f64,
    /// Integrated loudness of the mix as it is rendered, gain and limiter
    /// included; `None` when it was not measured (no limiter, so it is the
    /// target).
    pub reached: Option<f64>,
    /// The gain stopped at [`MOST_PUSH_DB`] past plain normalization.
    pub held_back: bool,
}

/// How to bring the timeline's mix to its loudness target, when it has one
/// and the mix is not silent: the gain that makes the mix as rendered, limiter
/// included, land on the target, or as close as [`MOST_PUSH_DB`] allows.
pub fn normalize(timeline: &Timeline) -> Result<Option<Normalization>> {
    let Some(target) = timeline.loudness else {
        return Ok(None);
    };
    let Some(before) = measure(timeline)? else {
        return Ok(None);
    };
    let plain = target - before;
    let mut found = Normalization {
        before,
        gain_db: plain,
        reached: None,
        held_back: false,
    };
    if timeline.limiter.is_none() {
        return Ok(Some(found));
    }
    // The limiter takes away more as the gain goes up: each measure gives
    // how much a dB of gain still adds, and the next gain goes by it.
    let most = plain + MOST_PUSH_DB;
    // The gain and loudness of the measure before the last one.
    let mut last: Option<(f64, f64)> = None;
    // The gain `found.reached` was measured with.
    let mut measured = None;
    for _ in 0..ROUNDS {
        let Some(reached) = rendered_loudness(timeline, found.gain_db)? else {
            break;
        };
        found.reached = Some(reached);
        measured = Some(found.gain_db);
        let short = target - reached;
        if short.abs() < CLOSE_LU || (found.held_back && short > 0.0) {
            break;
        }
        let slope = match last {
            Some((gain, loudness)) if found.gain_db != gain => {
                ((reached - loudness) / (found.gain_db - gain)).clamp(0.1, 1.0)
            }
            _ => 1.0,
        };
        last = Some((found.gain_db, reached));
        let next = found.gain_db + short / slope;
        found.held_back = next > most;
        found.gain_db = next.min(most);
    }
    // A gain found after the last measure is measured too, and kept when
    // it lands closer.
    if let (Some(gain), Some(loudness)) = (measured, found.reached)
        && gain != found.gain_db
    {
        let reached = rendered_loudness(timeline, found.gain_db)?;
        match reached.filter(|reached| (target - reached).abs() <= (target - loudness).abs()) {
            Some(reached) => found.reached = Some(reached),
            None => {
                found.gain_db = gain;
                found.reached = Some(loudness);
                found.held_back = gain >= most;
            }
        }
    }
    Ok(Some(found))
}

/// Integrated loudness of the whole mix as rendered with a gain of
/// `gain_db`, limiter included.
fn rendered_loudness(timeline: &Timeline, gain_db: f64) -> Result<Option<f64>> {
    let mut master = Master::with_gain(timeline, amplitude(gain_db) as f32, None);
    let mut meter = LoudnessMeter::of(timeline);
    for frame in 0..timeline.frames {
        meter.push(master.mix(frame)?);
    }
    Ok(meter.integrated())
}

/// Produces the final mix of a timeline, in any stretches asked for.
pub struct Master<'a> {
    timeline: &'a Timeline,
    /// Whether anything in the mix depends on what came before.
    remembers: bool,
    /// The loudness normalization.
    gain: f32,
    chain: Chain<'a>,
    limiter: Option<Limiter>,
    /// Samples the chain and the limiter still owe for their delay.
    owed: usize,
    /// Mixed samples not handed out yet; the first is at sample `position`.
    ready: VecDeque<f32>,
    position: Option<i64>,
    buffer: Vec<f32>,
    limited: Vec<f32>,
    out: Vec<f32>,
    /// Loudest sample of the last stretch before it was limited to full scale.
    pub peak: f32,
    /// Integrated loudness before normalization, when the timeline has a
    /// loudness target.
    pub measured: Option<f64>,
    /// How the mix is brought to its loudness target.
    pub normalization: Option<Normalization>,
    /// Whether to keep each track's energy per frame.
    recording: bool,
    /// What was kept while recording, from earlier chains (the mix
    /// started over).
    recorded: BTreeMap<i64, Vec<TrackEnergy>>,
    /// The one track heard, see [`Master::solo`].
    solo: Option<usize>,
}

impl<'a> Master<'a> {
    /// Prepares the mix. With a loudness target this measures the whole
    /// timeline first.
    pub fn new(timeline: &'a Timeline) -> Result<Self> {
        let normalization = match timeline.loudness.is_some() && Mixer::has_audio(timeline) {
            true => normalize(timeline)?,
            false => None,
        };
        Ok(Master::normalized(timeline, normalization))
    }

    /// Prepares the mix with the gain [`normalize`] found, so that it can
    /// be found elsewhere, or kept.
    pub fn normalized(timeline: &'a Timeline, normalization: Option<Normalization>) -> Self {
        let gain = normalization.map_or(1.0, |found| amplitude(found.gain_db) as f32);
        Master::with_gain(timeline, gain, normalization)
    }

    fn with_gain(timeline: &'a Timeline, gain: f32, normalization: Option<Normalization>) -> Self {
        let measured = normalization.map(|found| found.before);
        Master {
            timeline,
            remembers: timeline.limiter.is_some()
                || timeline.tracks.iter().any(|track| track.duck.is_some())
                || Mixer::remembers(timeline),
            gain,
            chain: Chain::new(timeline, 0),
            limiter: None,
            owed: 0,
            ready: VecDeque::new(),
            position: None,
            buffer: Vec::new(),
            limited: Vec::new(),
            out: Vec::new(),
            peak: 0.0,
            measured,
            normalization,
            recording: false,
            recorded: BTreeMap::new(),
            solo: None,
        }
    }

    /// The mix of `timeline` as it is before its loudness gain, with only
    /// track `solo` in it when one is given: ducked, filtered and limited
    /// (when the timeline has a limiter) as it is heard.
    pub(crate) fn solo(timeline: &'a Timeline, solo: Option<usize>) -> Self {
        let mut master = Master::with_gain(timeline, 1.0, None);
        master.solo = solo;
        master.chain.solo = solo;
        master
    }

    /// Keeps each track's energy in every frame mixed from now on, before
    /// ducking and everything done to the whole mix, for
    /// [`Master::track_energy`].
    pub fn record_tracks(&mut self) {
        self.recording = true;
        self.chain.energy.get_or_insert_with(BTreeMap::new);
    }

    /// Each track's energy in each frame mixed while recording, by frame.
    pub fn track_energy(&mut self) -> BTreeMap<i64, Vec<TrackEnergy>> {
        let mut all = std::mem::take(&mut self.recorded);
        all.extend(self.chain.energy.take().unwrap_or_default());
        if self.recording {
            self.chain.energy = Some(BTreeMap::new());
        }
        all
    }

    /// The interleaved stereo samples that play during `frame`.
    pub fn mix(&mut self, frame: i64) -> Result<&[f32]> {
        let samples = frame_start(self.timeline, frame)..frame_start(self.timeline, frame + 1);
        self.samples(samples)
    }

    /// The interleaved stereo samples `samples` (counted from the start of
    /// the timeline). Asking for the stretch right after the last one is
    /// cheap; anything else starts the mix over.
    pub fn samples(&mut self, samples: Range<i64>) -> Result<&[f32]> {
        if self.position != Some(samples.start) {
            self.restart(samples.start)?;
        }
        let wanted = (samples.end - samples.start).max(0) as usize * 2;
        while self.ready.len() < wanted {
            self.produce()?;
        }
        self.out.clear();
        self.out.extend(self.ready.drain(..wanted));
        self.position = Some(samples.end.max(samples.start));
        self.peak = self
            .out
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()));
        for sample in &mut self.out {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Ok(&self.out)
    }

    /// Starts the mix over so that the next sample out is `sample`.
    fn restart(&mut self, sample: i64) -> Result<()> {
        let timeline = self.timeline;
        let mut frame = 0;
        if !self.remembers {
            // Start at the frame that holds the sample.
            let rate = timeline.sample_rate as f64;
            frame = (sample as f64 / rate * timeline.fps.as_f64()).floor() as i64;
            while frame > 0 && frame_start(timeline, frame) > sample {
                frame -= 1;
            }
            while frame_start(timeline, frame + 1) <= sample {
                frame += 1;
            }
        }
        let kept = self.chain.energy.take();
        self.recorded.extend(kept.unwrap_or_default());
        self.chain = Chain::new(timeline, frame);
        self.chain.solo = self.solo;
        if self.recording {
            self.chain.energy = Some(BTreeMap::new());
        }
        self.limiter = timeline.limiter.as_ref().map(|limiter| {
            Limiter::new(
                timeline.sample_rate,
                amplitude(limiter.ceiling_db),
                limiter.release,
            )
        });
        self.owed = self.chain.lead + self.limiter.as_ref().map_or(0, Limiter::latency);
        self.ready.clear();
        let mut at = frame_start(timeline, frame);
        while at < sample {
            if self.ready.is_empty() {
                self.produce()?;
            }
            let dropped = (self.ready.len() / 2).min((sample - at) as usize);
            self.ready.drain(..dropped * 2);
            at += dropped as i64;
        }
        self.position = Some(sample);
        Ok(())
    }

    /// Mixes one more frame onto the end of `ready`.
    fn produce(&mut self) -> Result<()> {
        self.buffer.clear();
        self.chain.next(&mut self.buffer)?;
        if self.gain != 1.0 {
            self.buffer
                .iter_mut()
                .for_each(|sample| *sample *= self.gain);
        }
        let made = match &mut self.limiter {
            Some(limiter) => {
                self.limited.clear();
                limiter.process(&self.buffer, &mut self.limited);
                &self.limited
            }
            None => &self.buffer,
        };
        let owed = (self.owed * 2).min(made.len());
        self.owed -= owed / 2;
        self.ready.extend(&made[owed..]);
        Ok(())
    }
}

/// Bump when the mix of a timeline sounds different from before, so mixes
/// kept by older versions are not used.
/// 2: the loudness gain makes up for what the limiter takes away.
const SOUND_VERSION: u32 = 2;

/// A key for the mix of `frames`: what [`Master`] plays for them, and so
/// what it hands out, changes only when the key does.
///
/// It is made of the timeline with everything that cannot be heard taken
/// out (ids, notes, markers, the look of every clip, what text and shapes
/// show, the canvas), so a new kind of setting counts until it is taken out
/// here, and of the size and modification time of every media file played.
pub(crate) fn sound_key(timeline: &Timeline, frames: &Range<i64>) -> Result<String> {
    let mut files = std::collections::BTreeSet::new();
    let heard = audible(timeline, &mut files);
    let mut identities = String::new();
    for path in files {
        let metadata = std::fs::metadata(&path)
            .map_err(|error| anyhow::anyhow!("cannot read {}: {error}", path.display()))?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        identities.push_str(&format!(
            "[{} {} {modified}]",
            path.display(),
            metadata.len()
        ));
    }
    let text = format!("{SOUND_VERSION} {frames:?} {identities} {heard:?}");
    let digest = |salt: u8| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (salt, &text).hash(&mut hasher);
        hasher.finish()
    };
    Ok(format!("{:016x}{:016x}", digest(0), digest(1)))
}

/// `timeline` without what cannot be heard, and the media files it plays
/// added to `files`.
fn audible(
    timeline: &Timeline,
    files: &mut std::collections::BTreeSet<std::path::PathBuf>,
) -> Timeline {
    use dukcut_core::Source;
    use dukcut_core::project::{Animated, BlendMode, Effects, Fit, Frames, Grade};
    let mut heard = timeline.clone();
    heard.width = 0;
    heard.height = 0;
    heard.background = [0; 3];
    heard.background_gradient = None;
    // Each clip that plays one has its own copy, filled with its params.
    heard.compositions.clear();
    heard.markers.clear();
    heard.note = None;
    heard.metadata = None;
    heard.check_ignore.clear();
    heard.unused_assets.clear();
    heard.unused_styles.clear();
    for track in &mut heard.tracks {
        track.id.clear();
        track.note = None;
        track.matte = false;
        // Effects that do nothing at their settings.
        if track
            .audio
            .delay
            .as_ref()
            .is_some_and(|delay| delay.mix == 0.0)
        {
            track.audio.delay = None;
        }
        if track
            .audio
            .reverb
            .as_ref()
            .is_some_and(|reverb| reverb.mix == 0.0)
        {
            track.audio.reverb = None;
        }
        // A fade curve does nothing on a clip that neither fades nor
        // crosses over, and the track's crossfade nothing without a cut.
        let cuts = track.audio_cuts(timeline.fps);
        if track.audio.crossfade != 0.0 && cuts.iter().all(Option::is_none) {
            track.audio.crossfade = 0.0;
        }
        for (n, clip) in track.clips.iter_mut().enumerate() {
            let crosses = cuts[n].is_some() || cuts.get(n + 1).is_some_and(Option::is_some);
            if clip.fade_in == 0 && clip.fade_out == 0 && clip.transition.is_none() && !crosses {
                clip.audio.curve = None;
            }
        }
        for clip in &mut track.clips {
            clip.id.clear();
            if (clip.audio.denoise.as_ref()).is_some_and(|denoise| denoise.amount == 0.0) {
                clip.audio.denoise = None;
            }
            clip.note = None;
            clip.crop = None;
            clip.fit = Fit::default();
            clip.radius = Animated::Fixed(0.0);
            clip.scale = Animated::Fixed(dukcut_core::Scale::Uniform(1.0));
            clip.position = Animated::Fixed([0.0, 0.0]);
            clip.anchor = Animated::Fixed([0.0, 0.0]);
            clip.opacity = Animated::Fixed(1.0);
            clip.plane = None;
            clip.rotation = Animated::Fixed(0.0);
            clip.shake = None;
            clip.motion_blur = None;
            clip.mask = None;
            clip.shadow = None;
            clip.grade = Grade::default();
            clip.lut = None;
            clip.effects = Effects::default();
            clip.chroma_key = None;
            clip.luma_key = None;
            clip.matte = None;
            clip.blend = BlendMode::default();
            clip.frames = Frames::default();
            match &mut clip.source {
                Source::Media(media) => {
                    media.asset.clear();
                    media.picture = None;
                    media.transcript = None;
                    // A silent image sequence names a pattern, not a file.
                    if media.audio {
                        files.insert(media.path.clone());
                    }
                }
                Source::Composition(nested) => {
                    nested.id.clear();
                    nested.picture = false;
                    *nested.timeline = audible(&nested.timeline, files);
                }
                // Silent, whatever they show.
                Source::Text { .. }
                | Source::Scene(_)
                | Source::Shape(_)
                | Source::Visualizer(_) => clip.source = Source::Adjustment,
                Source::Adjustment => {}
            }
        }
    }
    heard
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline(track: &str, clip: &str) -> Timeline {
        timeline_with("", track, clip)
    }

    /// [`timeline`] with `output` added to the project's output, playing
    /// an asset of four channels in two audio streams.
    fn timeline_with(output: &str, track: &str, clip: &str) -> Timeline {
        let dir = std::env::temp_dir().join("dukcut-sound-keys");
        std::fs::create_dir_all(&dir).unwrap();
        // Written once: its modification time is part of every key.
        if !dir.join("a.wav").exists() {
            std::fs::write(dir.join("a.wav"), "not decoded").unwrap();
        }
        let json = format!(
            r#"{{"version": 1, "output": {{"width": 320, "height": 180, "fps": 30{output}}},
                "assets": {{"a": {{"path": "a.wav"}}}},
                "tracks": [{{"id": "v", "kind": "audio"{track}, "clips": [
                    {{"id": "c", "asset": "a", "start": 0, "duration": 2{clip}}}]}}]}}"#
        );
        let project = dukcut_core::Project::parse(&json).unwrap();
        let stream = |number| dukcut_core::AudioStreamInfo {
            stream: number,
            layout: None,
            channel_names: Vec::new(),
            codec: "pcm_s16le".into(),
            sample_rate: 48_000,
            channels: 4,
        };
        dukcut_core::resolve(&project, &dir, &mut |_| {
            Ok(dukcut_core::MediaInfo {
                audio_streams: vec![stream(1), stream(2)],
                duration: dukcut_core::Time::from_secs_f64(10.0),
                still: false,
                video: None,
                sequence: None,
                audio: Some(stream(1)),
            })
        })
        .unwrap()
    }

    #[test]
    fn silent_sequence_patterns_are_not_opened_for_the_sound_cache() {
        let mut tl = timeline("", "");
        let mut silent = tl.tracks[0].clone();
        let dukcut_core::Source::Media(media) = &mut silent.clips[0].source else {
            unreachable!()
        };
        media.path = "shot_%04d.png".into();
        media.rate = Some(tl.fps);
        media.audio = false;
        media.has_sound = false;
        tl.tracks.push(silent);
        sound_key(&tl, &(0..60)).unwrap();
    }

    #[test]
    fn channels_and_streams_said_as_they_are_leave_the_sound_key_as_it_was() {
        let key = |output: &str, clip: &str| {
            sound_key(&timeline_with(output, "", clip), &(0..60)).unwrap()
        };
        let plain = key("", "");
        assert_eq!(
            key(
                r#", "channels": "stereo""#,
                r#", "audio": {"channels": "stereo"}"#
            ),
            plain
        );
        // Each that changes what is heard changes it.
        let mut keys = vec![plain];
        for (output, clip) in [
            (r#", "channels": "mono""#, ""),
            ("", r#", "audio": {"stream": 2}"#),
            ("", r#", "audio": {"stream": 1}"#),
            ("", r#", "audio": {"channels": 3}"#),
            ("", r#", "audio": {"channels": [3, 4]}"#),
            ("", r#", "audio": {"channels": [4, 3]}"#),
        ] {
            let found = key(output, clip);
            assert!(!keys.contains(&found), "{output}{clip}");
            keys.push(found);
        }
    }

    #[test]
    fn effects_that_do_nothing_leave_the_sound_key_as_it_was() {
        let key = |track: &str, clip: &str| sound_key(&timeline(track, clip), &(0..60)).unwrap();
        let plain = key("", "");
        let silent = key(
            r#", "audio": {"delay": {"mix": 0}, "reverb": {"mix": 0}}"#,
            r#", "audio": {"denoise": {"amount": 0}}"#,
        );
        assert_eq!(silent, plain);
        // Nor do a crossfade of 0, a split of 0, a curve on a clip with no
        // fade, or a track's crossfade on a track without a cut.
        let uncrossed = key(
            r#", "audio": {"crossfade": 0.01, "delay": {"mix": 0}}"#,
            r#", "audio": {"crossfade": 0, "split": 0, "curve": "exp", "denoise": {"amount": 0}}"#,
        );
        assert_eq!(uncrossed, plain);
        // Each that does something changes it.
        let mut keys = vec![plain];
        for (track, clip) in [
            ("", r#", "audio": {"denoise": {}}"#),
            ("", r#", "audio": {"denoise": {"profile": [0, 1]}}"#),
            (r#", "audio": {"delay": {}}"#, ""),
            (r#", "audio": {"delay": {"ping_pong": true}}"#, ""),
            (r#", "audio": {"reverb": {}}"#, ""),
            (r#", "audio": {"reverb": {"damping": 0}}"#, ""),
            ("", r#", "fade_in": 0.5"#),
            ("", r#", "fade_in": 0.5, "audio": {"curve": "exp"}"#),
            (
                "",
                r#", "fade_in": 0.5, "audio": {"curve": "exp", "denoise": {}}"#,
            ),
        ] {
            let found = key(track, clip);
            assert!(!keys.contains(&found), "{track}{clip}");
            keys.push(found);
        }
    }
}
