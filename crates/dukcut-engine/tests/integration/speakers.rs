//! Telling two speakers apart by the channel each is recorded on: tone
//! bursts on the left, then on the right, then on both at once.

use dukcut_engine::speakers::{by_channel, levels_cached};

use crate::common::media::wav;
use crate::common::workspace;

#[test]
fn each_word_goes_to_the_louder_channel_and_close_ones_are_unsure() {
    let dir = workspace("speakers-by-channel");
    let path = dir.join("lavs.wav");
    // A loud voice on one side, its faint bleed on the other: 0-1 s left,
    // 1.5-2.5 s right, 3-4 s both nearly as loud, silence after.
    let burst = |t: f64, loud: bool| {
        let level = match (t, loud) {
            (t, true) if t < 1.0 => 0.3,
            (t, false) if t < 1.0 => 0.01,
            (t, true) if (1.5..2.5).contains(&t) => 0.01,
            (t, false) if (1.5..2.5).contains(&t) => 0.3,
            (t, true) if (3.0..4.0).contains(&t) => 0.3,
            (t, false) if (3.0..4.0).contains(&t) => 0.24,
            _ => 0.0,
        };
        level * (2.0 * std::f64::consts::PI * 200.0 * t).sin()
    };
    wav(&path, 5.0, |t| burst(t, true), |t| burst(t, false));
    let words = [(0.1, 0.5), (0.5, 0.95), (1.6, 2.4), (3.2, 3.6), (4.2, 4.6)];
    let (levels, cached) = levels_cached(&path).unwrap();
    assert!(!cached);
    let found = by_channel(&levels, &words, 6.0);
    let said: Vec<(usize, bool)> = found.iter().map(|c| (c.channel, c.unsure)).collect();
    // Left, left, right; both (left a little louder, unsure); silence.
    assert_eq!(
        said,
        [(0, false), (0, false), (1, false), (0, true), (0, true)]
    );
    // 0.3 against 0.01 is about 29.5 dB; 0.3 against 0.24 about 1.9 dB.
    assert!((found[0].louder_db - 29.5).abs() < 0.3, "{:?}", found[0]);
    assert!((found[3].louder_db - 1.9).abs() < 0.3, "{:?}", found[3]);
    // A lower margin makes the close one sure.
    assert!(!by_channel(&levels, &words[3..4], 1.0)[0].unsure);
    // Measured once, then read back as it was.
    let (again, cached) = levels_cached(&path).unwrap();
    assert!(cached);
    assert_eq!(again, levels);
}
