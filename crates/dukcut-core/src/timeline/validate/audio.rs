//! Checks of sound: filters and dynamics, ducking and loudness.

use crate::project::{self, Project};
use crate::timeline::Issue;

pub(in crate::timeline) fn mixing_issues(project: &Project) -> Vec<Issue> {
    let mut issues = Vec::new();
    let range = |path: String, value: f64, (min, max): (f64, f64), what: &str, hint: &str| {
        (!(value.is_finite() && min <= value && value <= max)).then(|| {
            Issue::new(
                "invalid_value",
                path,
                format!("{what} is {value}, must be between {min} and {max}"),
            )
            .hint(hint)
        })
    };
    if let Some(limiter) = &project.output.limiter {
        issues.extend(range(
            "/output/limiter/ceiling_db".into(),
            limiter.ceiling_db,
            (-24.0, 0.0),
            "limiter ceiling_db",
            "a ceiling is at or below full scale; -1 leaves room for encoding",
        ));
        issues.extend(range(
            "/output/limiter/release".into(),
            limiter.release,
            (0.001, 2.0),
            "limiter release",
            "seconds; 0.1 is a good start",
        ));
    }
    if let Some(loudness) = project.output.loudness {
        issues.extend(range(
            "/output/loudness".into(),
            loudness,
            (-70.0, -5.0),
            "loudness",
            "LUFS: -14 suits online video, -23 is EBU R128 broadcast",
        ));
    }
    let known: Vec<&str> = project.tracks.iter().map(|t| t.id.as_str()).collect();
    for (t, track) in project.tracks.iter().enumerate() {
        let Some(duck) = &track.duck else { continue };
        let path = format!("/tracks/{t}/duck");
        if duck.under.is_empty() {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/under"),
                    format!("track {}: duck.under names no track", track.id),
                )
                .hint("list the ids of the tracks it should duck under, e.g. [\"voice\"]"),
            );
        }
        for (i, id) in duck.under.iter().enumerate() {
            if *id == track.id {
                issues.push(
                    Issue::new(
                        "duck_under_itself",
                        format!("{path}/under/{i}"),
                        format!("track {} cannot duck under itself", track.id),
                    )
                    .hint("name the other tracks whose sound should lower this one"),
                );
            } else if !known.contains(&id.as_str()) {
                let others: Vec<&str> = known.iter().copied().filter(|k| *k != track.id).collect();
                issues.push(
                    Issue::new(
                        "unknown_track",
                        format!("{path}/under/{i}"),
                        format!("track {}: duck.under names no track {id:?}", track.id),
                    )
                    .hint(format!(
                        "tracks: {}",
                        if others.is_empty() {
                            "none".into()
                        } else {
                            others.join(", ")
                        }
                    )),
                );
            }
        }
        let what = |name: &str| format!("track {}: duck {name}", track.id);
        if duck.amount_db > 0.0 {
            issues.push(
                Issue::new(
                    "invalid_value",
                    format!("{path}/amount_db"),
                    format!(
                        "{} is {}, must be 0 or below",
                        what("amount_db"),
                        duck.amount_db
                    ),
                )
                .hint(format!("ducking lowers the sound: use {}", -duck.amount_db)),
            );
        } else {
            issues.extend(range(
                format!("{path}/amount_db"),
                duck.amount_db,
                (-60.0, 0.0),
                &what("amount_db"),
                "-12 is a usual amount for music under a voice",
            ));
        }
        issues.extend(range(
            format!("{path}/threshold_db"),
            duck.threshold_db,
            (-90.0, 0.0),
            &what("threshold_db"),
            "dB relative to full scale; -40 catches speech and ignores room noise",
        ));
        for (name, value, max) in [
            ("attack", duck.attack, 5.0),
            ("hold", duck.hold, 10.0),
            ("release", duck.release, 10.0),
        ] {
            issues.extend(range(
                format!("{path}/{name}"),
                value,
                (0.0, max),
                &what(name),
                "seconds",
            ));
        }
    }
    issues
}

/// Problems with the filters, EQ, gate and compressor of a clip or a track,
/// whose `audio` is at JSON pointer `path`. `who` names it, e.g. `clip a`.
pub(in crate::timeline) fn audio_issues(
    chain: project::Chain,
    path: &str,
    who: &str,
    rate: u32,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let nyquist = rate as f64 / 2.0;
    let mut range = |at: String, value: f64, (min, max): (f64, f64), what: String, hint: &str| {
        if !(value.is_finite() && min <= value && value <= max) {
            issues.push(
                Issue::new(
                    "invalid_value",
                    at,
                    format!("{who}: {what} is {value}, must be between {min} and {max}"),
                )
                .hint(hint),
            );
        }
    };
    // Below Nyquist, with a little room: a filter there does nothing useful.
    let top = (nyquist * 0.98).floor();
    let hz = format!(
        "Hz, above 0 and below half the sample rate ({nyquist} Hz); 80 for rumble, 8000 for hiss"
    );
    for (name, cutoff) in [("highpass", chain.highpass), ("lowpass", chain.lowpass)] {
        if let Some(cutoff) = cutoff {
            range(
                format!("{path}/{name}"),
                cutoff,
                (1.0, top),
                format!("audio {name}"),
                &hz,
            );
        }
    }
    for (n, band) in chain.eq.iter().enumerate() {
        let at = |name: &str| format!("{path}/eq/{n}/{name}");
        range(
            at("freq"),
            band.freq,
            (1.0, top),
            format!("audio eq {n} freq"),
            &hz,
        );
        range(
            at("gain_db"),
            band.gain_db,
            (-24.0, 24.0),
            format!("audio eq {n} gain_db"),
            "dB: positive boosts, negative cuts; a few dB is usually enough",
        );
        range(
            at("q"),
            band.q,
            (0.05, 20.0),
            format!("audio eq {n} q"),
            "0.7 is broad, 1 about an octave and a third, 5 narrow",
        );
    }
    if let Some(gate) = chain.gate {
        let at = |name: &str| format!("{path}/gate/{name}");
        range(
            at("threshold_db"),
            gate.threshold_db,
            (-100.0, 0.0),
            "audio gate threshold_db".into(),
            "dBFS, between the noise floor and the quietest sound to keep; -50 is a start",
        );
        range(
            at("range_db"),
            gate.range_db,
            (-100.0, 0.0),
            "audio gate range_db".into(),
            "how much the gate lowers the sound, negative: -40, or -100 for silence",
        );
        for (name, value, max) in [
            ("attack", gate.attack, 1.0),
            ("hold", gate.hold, 5.0),
            ("release", gate.release, 5.0),
        ] {
            range(
                at(name),
                value,
                (0.0, max),
                format!("audio gate {name}"),
                "seconds",
            );
        }
    }
    if let Some(compressor) = chain.compressor {
        let at = |name: &str| format!("{path}/compressor/{name}");
        range(
            at("threshold_db"),
            compressor.threshold_db,
            (-60.0, 0.0),
            "audio compressor threshold_db".into(),
            "dBFS; -20 suits speech",
        );
        range(
            at("ratio"),
            compressor.ratio,
            (1.0, 20.0),
            "audio compressor ratio".into(),
            "1 changes nothing, 3 suits speech, 10 and above is close to a limiter",
        );
        range(
            at("attack"),
            compressor.attack,
            (0.0, 1.0),
            "audio compressor attack".into(),
            "seconds; 0.01 suits speech",
        );
        range(
            at("release"),
            compressor.release,
            (0.001, 5.0),
            "audio compressor release".into(),
            "seconds; 0.15 suits speech",
        );
        range(
            at("makeup_db"),
            compressor.makeup_db,
            (0.0, 30.0),
            "audio compressor makeup_db".into(),
            "dB added after compressing; or leave it at 0 and set output.loudness",
        );
        range(
            at("knee_db"),
            compressor.knee_db,
            (0.0, 24.0),
            "audio compressor knee_db".into(),
            "dB; 0 is a hard knee, 6 a gentle one",
        );
    }
    if let (Some(high), Some(low)) = (chain.highpass, chain.lowpass)
        && high.is_finite()
        && low.is_finite()
        && high >= low
    {
        issues.push(
            Issue::new(
                "invalid_value",
                format!("{path}/lowpass"),
                format!("{who}: audio lowpass {low} Hz is not above highpass {high} Hz, so nothing would be heard"),
            )
            .hint("keep the band between them: highpass below lowpass, e.g. 80 and 12000"),
        );
    }
    issues
}
