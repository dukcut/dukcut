// An original 120 bpm cue. Oscillator phases restart at zero on each note.
export function score(): Buffer {
  const rate = 48000,
    length = 30 * rate,
    tau = Math.PI * 2;
  const wav = Buffer.alloc(44 + 2 * length);
  wav.write("RIFF");
  wav.writeUInt32LE(wav.length - 8, 4);
  wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16);
  wav.writeUInt16LE(1, 20);
  wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(rate, 24);
  wav.writeUInt32LE(2 * rate, 28);
  wav.writeUInt16LE(2, 32);
  wav.writeUInt16LE(16, 34);
  wav.write("data", 36);
  wav.writeUInt32LE(length * 2, 40);

  const mix = new Float32Array(length);
  function note(
    start: number,
    midi: number,
    seconds: number,
    level: number,
    soft = false,
  ) {
    const hz = 440 * 2 ** ((midi - 69) / 12);
    const first = Math.round(start * rate);
    for (let i = first; i < Math.min(length, first + seconds * rate); i++) {
      const t = (i - first) / rate,
        a = tau * hz * t;
      const amp =
        Math.min(1, t / (soft ? 0.18 : 0.009)) * (1 - t / seconds) ** 2;
      const sound = soft
        ? Math.sin(a) + 0.5 * Math.sin(a * 1.003)
        : Math.sin(a + 0.42 * Math.sin(2 * a) * Math.exp(-6 * t)) +
          0.16 * Math.sin(a * 3);
      mix[i] = mix[i]! + level * amp * sound;
    }
  }
  const chords = [
    [38, 57, 62, 65, 69],
    [34, 53, 60, 62, 65],
    [41, 57, 60, 65, 69],
    [36, 55, 60, 64, 67],
  ];
  for (let bar = 0; bar < 15; bar++) {
    const at = bar * 2,
      chord = chords[bar >= 13 ? 0 : bar % 4]!;
    note(at, chord[0]!, 3.3, 0.23, true);
    for (const m of chord.slice(1)) note(at, m, 3.4, 0.052, true);
    const pattern =
      bar === 14 ? [3] : bar >= 5 && bar < 9 ? [2, 4] : [1, 3, 4, 2, 3];
    pattern.forEach((k, j) =>
      note(at + [0, 0.5, 0.75, 1.25, 1.5][j]!, chord[k]! + 12, 1.25, 0.108),
    );
  }
  for (let beat = 8; beat < 52; beat++) {
    if (beat >= 26 && beat < 42 && beat % 2) continue;
    const first = (beat * rate) / 2;
    for (let j = 0; j < rate / 4; j++) {
      const t = j / rate;
      mix[first + j] =
        mix[first + j]! +
        0.24 *
          Math.sin(tau * (52 * t + 1.4 * (1 - Math.exp(-48 * t)))) *
          Math.exp(-23 * t);
    }
  }
  for (let i = 0; i < length; i++) {
    const fade = Math.min(1, (length - i) / rate / 1.6);
    wav.writeInt16LE(Math.round(30000 * fade * Math.tanh(mix[i]!)), 44 + 2 * i);
  }
  return wav;
}
