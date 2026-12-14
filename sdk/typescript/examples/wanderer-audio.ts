// Multi-track procedural soundtrack, biome ambiences, surface-accurate footsteps,
// and cinematic sound effects for `wanderer.ts` (48 kHz stereo 16-bit PCM WAV).

const RATE = 48000;

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function smoothstep(e0: number, e1: number, x: number): number {
  const t = Math.max(0, Math.min(1, (x - e0) / (e1 - e0)));
  return t * t * (3 - 2 * t);
}

function encodeWavStereo(left: Float32Array, right: Float32Array, drive = 1.0): Buffer {
  const n = left.length;
  const dataSize = n * 4;
  const buf = Buffer.alloc(44 + dataSize);
  buf.write("RIFF", 0);
  buf.writeUInt32LE(36 + dataSize, 4);
  buf.write("WAVEfmt ", 8);
  buf.writeUInt32LE(16, 16);
  buf.writeUInt16LE(1, 20);
  buf.writeUInt16LE(2, 22);
  buf.writeUInt32LE(RATE, 24);
  buf.writeUInt32LE(RATE * 4, 28);
  buf.writeUInt16LE(4, 32);
  buf.writeUInt16LE(16, 34);
  buf.write("data", 36);
  buf.writeUInt32LE(dataSize, 40);
  let pos = 44;
  for (let i = 0; i < n; i++) {
    const l = Math.tanh((left[i] ?? 0) * drive);
    const r = Math.tanh((right[i] ?? 0) * drive);
    buf.writeInt16LE(Math.max(-32767, Math.min(32767, Math.round(l * 31500))), pos);
    buf.writeInt16LE(Math.max(-32767, Math.min(32767, Math.round(r * 31500))), pos + 2);
    pos += 4;
  }
  return buf;
}

/** MIDI note number -> frequency in Hz (A4 = 69 = 440 Hz). */
function midi(note: number): number {
  return 440 * Math.pow(2, (note - 69) / 12);
}

/** Constant-power stereo pan helper (-1 left .. +1 right). */
function addStereo(
  left: Float32Array,
  right: Float32Array,
  idx: number,
  sample: number,
  pan: number,
): void {
  if (idx < 0 || idx >= left.length) return;
  const p = ((Math.max(-1, Math.min(1, pan)) + 1) * Math.PI) / 4;
  left[idx] = (left[idx] ?? 0) + sample * Math.cos(p);
  right[idx] = (right[idx] ?? 0) + sample * Math.sin(p);
}

/** Simple 2-pole resonant state-variable filter for realistic wind, snow, grass & canyon shaping. */
class SvFilter {
  private lp = 0;
  private bp = 0;
  step(input: number, freqHz: number, q: number): { lp: number; bp: number; hp: number } {
    const f = Math.min(0.85, 2 * Math.sin((Math.PI * Math.min(freqHz, RATE * 0.42)) / RATE));
    const damp = 1 / Math.max(0.5, q);
    const hp = input - this.lp - damp * this.bp;
    this.bp += f * hp;
    this.lp += f * this.bp;
    return { lp: this.lp, bp: this.bp, hp };
  }
}

/**
 * Physical-modeling Karplus-Strong plucked acoustic string (warm nylon guitar / Celtic harp).
 */
function addPluckedString(
  left: Float32Array,
  right: Float32Array,
  startSec: number,
  freqHz: number,
  durationSec: number,
  gain: number,
  pan: number,
  brightness: number, // 0.15 (mellow harp/felt) .. 0.85 (crisp acoustic guitar)
  seed: number,
): void {
  const start = Math.floor(startSec * RATE);
  const len = Math.min(left.length - start, Math.floor(durationSec * RATE));
  if (len <= 0) return;

  const period = Math.max(8, Math.round(RATE / freqHz));
  const ring = new Float32Array(period);
  const rng = mulberry32(seed);

  // Softly filtered finger-pluck burst (pink-ish noise + fundamental body impulse)
  let lp = 0;
  const exciteCut = 0.08 + brightness * 0.48;
  for (let i = 0; i < period; i++) {
    const raw = rng() * 2 - 1;
    lp += (raw - lp) * exciteCut;
    const body = Math.sin((2 * Math.PI * i) / period) * 0.35;
    ring[i] = lp * 0.72 + body;
  }

  // Natural string damping tuned so lower notes ring warmer & longer
  const damp = 0.9968 - Math.min(0.004, (freqHz / 1200) * 0.003);
  const blend = 0.28 + brightness * 0.36;
  const bodyFilt = new SvFilter();

  let ptr = 0;
  for (let k = 0; k < len; k++) {
    const cur = ring[ptr] ?? 0;
    const nxt = ring[(ptr + 1) % period] ?? 0;
    const filtered = (cur * blend + nxt * (1 - blend)) * damp;
    ring[ptr] = filtered;
    ptr = (ptr + 1) % period;

    const dt = k / RATE;
    const attack = Math.min(1, dt / 0.0045);
    const release = dt > durationSec - 0.15 ? Math.max(0, (durationSec - dt) / 0.15) : 1;
    // Warm wooden acoustic body resonance around 190 Hz blended subtly with dry string
    const res = bodyFilt.step(cur, 195, 1.4).bp * 0.22;
    const s = (cur * 0.92 + res) * attack * release * gain * 2.3;
    addStereo(left, right, start + k, s, pan);
  }
}

/** Warm felt-piano note (mellow hammered fundamental + soft woody attack + subtle detuned unison). */
function addFeltPiano(
  left: Float32Array,
  right: Float32Array,
  startSec: number,
  freqHz: number,
  durationSec: number,
  gain: number,
  pan: number,
  seed: number,
): void {
  const start = Math.floor(startSec * RATE);
  const len = Math.min(left.length - start, Math.floor(durationSec * RATE));
  if (len <= 0) return;
  const rng = mulberry32(seed);
  const hammerF = new SvFilter();

  for (let k = 0; k < len; k++) {
    const dt = k / RATE;
    const atk = 1 - Math.exp(-dt / 0.009);
    const decay = Math.exp(-dt / (durationSec * 0.48));
    const tail = dt > durationSec - 0.2 ? Math.max(0, (durationSec - dt) / 0.2) : 1;

    // Slight inharmonicity + warm detuned piano double-string unison
    const p1 = 2 * Math.PI * freqHz * dt;
    const p2 = 2 * Math.PI * (freqHz * 1.0014) * dt + 0.7;
    const body =
      0.56 * Math.sin(p1) +
      0.34 * Math.sin(p2) +
      0.24 * Math.sin(p1 * 2.001) * Math.exp(-dt / (durationSec * 0.28)) +
      0.08 * Math.sin(p1 * 3.004) * Math.exp(-dt / (durationSec * 0.14)) +
      0.03 * Math.sin(p1 * 4.009) * Math.exp(-dt / 0.16);

    // Subtle soft felt-hammer thump on the first 25ms
    let hammer = 0;
    if (dt < 0.03) {
      const hEnv = Math.exp(-dt / 0.007);
      hammer = hammerF.step(rng() * 2 - 1, 520, 0.9).lp * hEnv * 0.14;
    }

    const s = (body * decay + hammer) * atk * tail * gain;
    addStereo(left, right, start + k, s, pan);
  }
}

/** Ethereal celesta / crystal bell-harp note for the starry twilight finale. */
function addCrystalBell(
  left: Float32Array,
  right: Float32Array,
  startSec: number,
  freqHz: number,
  durationSec: number,
  gain: number,
  pan: number,
): void {
  const start = Math.floor(startSec * RATE);
  const len = Math.min(left.length - start, Math.floor(durationSec * RATE));
  if (len <= 0) return;

  for (let k = 0; k < len; k++) {
    const dt = k / RATE;
    const atk = Math.min(1, dt / 0.005);
    const p = 2 * Math.PI * freqHz * dt;
    const shimmer = 1 + 0.08 * Math.sin(2 * Math.PI * 3.4 * dt);
    const sig =
      Math.sin(p) * Math.exp(-dt / (durationSec * 0.42)) * shimmer +
      0.28 * Math.sin(p * 2.756) * Math.exp(-dt / (durationSec * 0.18)) +
      0.14 * Math.sin(p * 5.404) * Math.exp(-dt / (durationSec * 0.09));
    addStereo(left, right, start + k, sig * atk * gain, pan);
  }
}

// ---------------------------------------------------------------------------
// 1. Track 1: Warm String Ensemble & Felt-Piano Harmonic Bed (36s)
// ---------------------------------------------------------------------------

export function makeStringsAndPiano(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);

  // Expressive 4-act cinematic chord progression (2 chords per 9s act = 4.5s each):
  //   Act I   (Ice):    Dadd9  -> Bm9
  //   Act II  (Meadow): Gmaj9  -> Em9
  //   Act III (Rocky):  Cmaj7#11 -> Em9
  //   Act IV  (Cosmic): Dmaj9  -> Dmaj9 (luminous high resolve)
  interface ChordSpan {
    start: number;
    end: number;
    notes: number[]; // MIDI notes (bass, cello, viola, violin1, violin2)
    pianoVoicing: number[];
    warmth: number;
  }

  const chords: ChordSpan[] = [
    { start: 0.0, end: 4.5, notes: [38, 50, 57, 64, 66], pianoVoicing: [50, 57, 64, 66], warmth: 0.72 }, // Dadd9
    { start: 4.5, end: 9.0, notes: [35, 47, 54, 61, 62], pianoVoicing: [47, 54, 61, 66], warmth: 0.78 }, // Bm9
    { start: 9.0, end: 13.5, notes: [43, 55, 62, 66, 69], pianoVoicing: [55, 59, 62, 66, 69], warmth: 0.92 }, // Gmaj9
    { start: 13.5, end: 18.0, notes: [40, 52, 59, 62, 66], pianoVoicing: [52, 59, 62, 66, 71], warmth: 0.95 }, // Em9
    { start: 18.0, end: 22.5, notes: [36, 48, 55, 59, 66], pianoVoicing: [48, 55, 59, 64, 66], warmth: 0.86 }, // Cmaj7#11
    { start: 22.5, end: 27.0, notes: [40, 52, 59, 66, 67], pianoVoicing: [52, 59, 62, 66, 67], warmth: 0.88 }, // Em9
    { start: 27.0, end: 31.5, notes: [42, 54, 61, 64, 69], pianoVoicing: [54, 61, 64, 69, 73], warmth: 0.9 }, // F#m11
    { start: 31.5, end: 36.0, notes: [38, 50, 57, 61, 66], pianoVoicing: [50, 57, 61, 66, 74], warmth: 0.85 }, // Dmaj9 resolve
  ];

  // Bowed string ensemble: 3 subtly detuned saw-softened voices per chord tone with gentle vibrato
  for (let cIdx = 0; cIdx < chords.length; cIdx++) {
    const ch = chords[cIdx]!;
    const padStart = Math.max(0, ch.start - 0.8);
    const padEnd = Math.min(durationSec, ch.end + 1.2);
    const i0 = Math.floor(padStart * RATE);
    const i1 = Math.min(n, Math.floor(padEnd * RATE));
    const fadeIn = ch.start === 0 ? 2.4 : 1.4;
    const fadeOut = ch.end >= durationSec ? 3.2 : 1.6;

    for (let vIdx = 0; vIdx < ch.notes.length; vIdx++) {
      const fBase = midi(ch.notes[vIdx]!);
      const isBass = vIdx === 0;
      const pan = isBass ? 0.0 : ((vIdx - 2.5) / 2.5) * 0.55;
      const vGain = (isBass ? 0.11 : 0.058) * ch.warmth;
      const detunes = isBass ? [1.0, 1.0018] : [0.9978, 1.0, 1.0023];
      const vibRate = 4.6 + vIdx * 0.35;
      const vibDepth = isBass ? 0.0012 : 0.0028;

      for (let i = i0; i < i1; i++) {
        const t = i / RATE;
        const envIn = smoothstep(padStart, padStart + fadeIn, t);
        const envOut = 1 - smoothstep(padEnd - fadeOut, padEnd, t);
        const swell = 0.82 + 0.18 * Math.sin(t * 0.7 + vIdx);
        const env = envIn * envOut * swell;
        if (env <= 0.0001) continue;

        const vib = 1 + vibDepth * Math.sin(2 * Math.PI * vibRate * t + vIdx * 1.4);
        let sum = 0;
        for (let d = 0; d < detunes.length; d++) {
          const ph = 2 * Math.PI * fBase * detunes[d]! * vib * t + d * 1.9 + cIdx;
          // Warm bowed-string harmonic spectrum (gentle odd+even rolloff)
          sum +=
            Math.sin(ph) * 0.62 +
            Math.sin(ph * 2) * 0.24 +
            Math.sin(ph * 3) * 0.09 +
            Math.sin(ph * 4) * 0.035;
        }
        addStereo(left, right, i, (sum / detunes.length) * env * vGain, pan);
      }
    }

    // Soft rolled felt-piano chord right on each harmonic change (and gentle mid-bar re-voicing)
    for (let k = 0; k < ch.pianoVoicing.length; k++) {
      const note = ch.pianoVoicing[k]!;
      const roll = k * 0.065;
      const pan = -0.22 + (k / Math.max(1, ch.pianoVoicing.length - 1)) * 0.44;
      addFeltPiano(
        left,
        right,
        ch.start + 0.15 + roll,
        midi(note),
        4.2,
        0.095,
        pan,
        100 + cIdx * 31 + k * 7,
      );
      // Gentle tender answer halfway through the bar
      if (k >= 1 && ch.start + 2.4 < durationSec - 2.0) {
        addFeltPiano(
          left,
          right,
          ch.start + 2.4 + (k - 1) * 0.055,
          midi(note),
          2.8,
          0.058,
          -pan * 0.7,
          500 + cIdx * 31 + k * 7,
        );
      }
    }
  }

  return encodeWavStereo(left, right, 1.05);
}

// ---------------------------------------------------------------------------
// 2. Track 2: Expressive Acoustic Guitar / Harp & Starlight Celesta Melody (36s)
// ---------------------------------------------------------------------------

export function makeAcousticMelody(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);

  // Synced to the hiker's 1.20s stroll (quarter beat = 0.60s, eighth = 0.30s)
  interface NoteEvt {
    t: number;
    note: number;
    dur: number;
    gain: number;
    pan: number;
    kind: "harp" | "guitar" | "bell";
  }

  const melody: NoteEvt[] = [
    // Act I (0-9s): Delicate snow-dawn harp motif (spacious, wondrous)
    { t: 0.6, note: 62, dur: 2.8, gain: 0.18, pan: -0.18, kind: "harp" }, // D4
    { t: 1.2, note: 69, dur: 2.8, gain: 0.2, pan: 0.12, kind: "harp" }, // A4
    { t: 1.8, note: 76, dur: 3.0, gain: 0.22, pan: -0.08, kind: "harp" }, // E5
    { t: 2.7, note: 74, dur: 2.6, gain: 0.19, pan: 0.2, kind: "harp" }, // D5
    { t: 3.6, note: 78, dur: 3.2, gain: 0.23, pan: -0.14, kind: "harp" }, // F#5
    { t: 4.8, note: 71, dur: 2.6, gain: 0.18, pan: 0.16, kind: "harp" }, // B4
    { t: 5.4, note: 73, dur: 2.6, gain: 0.19, pan: -0.1, kind: "harp" }, // C#5
    { t: 6.0, note: 74, dur: 3.0, gain: 0.22, pan: 0.08, kind: "harp" }, // D5
    { t: 7.2, note: 78, dur: 2.8, gain: 0.2, pan: -0.2, kind: "harp" }, // F#5
    { t: 8.1, note: 76, dur: 2.6, gain: 0.18, pan: 0.14, kind: "harp" }, // E5

    // Act II (9-18s): Sunlit meadow acoustic fingerpicking + joyful lyrical climb
    { t: 9.0, note: 67, dur: 2.4, gain: 0.2, pan: -0.25, kind: "guitar" }, // G4
    { t: 9.6, note: 71, dur: 2.4, gain: 0.21, pan: 0.18, kind: "guitar" }, // B4
    { t: 10.2, note: 74, dur: 2.6, gain: 0.23, pan: -0.1, kind: "guitar" }, // D5
    { t: 10.8, note: 78, dur: 3.0, gain: 0.24, pan: 0.22, kind: "guitar" }, // F#5
    { t: 11.4, note: 76, dur: 2.4, gain: 0.21, pan: -0.16, kind: "guitar" }, // E5
    { t: 12.0, note: 74, dur: 2.8, gain: 0.22, pan: 0.08, kind: "guitar" }, // D5
    { t: 12.9, note: 71, dur: 2.5, gain: 0.19, pan: -0.2, kind: "guitar" }, // B4
    { t: 13.8, note: 76, dur: 2.8, gain: 0.23, pan: 0.15, kind: "guitar" }, // E5
    { t: 14.4, note: 79, dur: 3.0, gain: 0.24, pan: -0.06, kind: "guitar" }, // G5
    { t: 15.0, note: 78, dur: 2.6, gain: 0.22, pan: 0.22, kind: "guitar" }, // F#5
    { t: 15.6, note: 74, dur: 2.6, gain: 0.2, pan: -0.18, kind: "guitar" }, // D5
    { t: 16.5, note: 71, dur: 2.8, gain: 0.19, pan: 0.1, kind: "guitar" }, // B4
    { t: 17.4, note: 69, dur: 2.6, gain: 0.18, pan: -0.12, kind: "guitar" }, // A4

    // Act III (18-27s): Warm resonant desert-canyon acoustic guitar (lower, soulful)
    { t: 18.3, note: 60, dur: 2.8, gain: 0.21, pan: -0.22, kind: "guitar" }, // C4
    { t: 18.9, note: 67, dur: 2.8, gain: 0.22, pan: 0.18, kind: "guitar" }, // G4
    { t: 19.5, note: 71, dur: 3.0, gain: 0.23, pan: -0.08, kind: "guitar" }, // B4
    { t: 20.4, note: 74, dur: 2.8, gain: 0.21, pan: 0.24, kind: "guitar" }, // D5
    { t: 21.0, note: 78, dur: 3.2, gain: 0.24, pan: -0.15, kind: "guitar" }, // F#5 (#11 desert color!)
    { t: 22.2, note: 76, dur: 2.8, gain: 0.21, pan: 0.12, kind: "guitar" }, // E5
    { t: 22.8, note: 71, dur: 2.8, gain: 0.2, pan: -0.2, kind: "guitar" }, // B4
    { t: 23.7, note: 67, dur: 2.8, gain: 0.22, pan: 0.16, kind: "guitar" }, // G4
    { t: 24.3, note: 69, dur: 2.8, gain: 0.21, pan: -0.1, kind: "guitar" }, // A4
    { t: 25.2, note: 71, dur: 3.0, gain: 0.22, pan: 0.2, kind: "guitar" }, // B4
    { t: 26.1, note: 74, dur: 2.8, gain: 0.2, pan: -0.14, kind: "guitar" }, // D5

    // Act IV (27-36s): Starlight twilight — harp & crystal celesta echoing the opening theme!
    { t: 27.3, note: 73, dur: 3.4, gain: 0.18, pan: -0.2, kind: "bell" }, // C#5
    { t: 27.9, note: 76, dur: 3.4, gain: 0.19, pan: 0.22, kind: "bell" }, // E5
    { t: 28.5, note: 81, dur: 3.8, gain: 0.2, pan: -0.1, kind: "bell" }, // A5
    { t: 29.4, note: 78, dur: 3.4, gain: 0.19, pan: 0.18, kind: "harp" }, // F#5
    { t: 30.0, note: 76, dur: 3.2, gain: 0.18, pan: -0.16, kind: "harp" }, // E5
    { t: 31.2, note: 86, dur: 4.2, gain: 0.17, pan: 0.15, kind: "bell" }, // D6 (aligned with shooting star!)
    { t: 31.8, note: 81, dur: 4.0, gain: 0.18, pan: -0.15, kind: "bell" }, // A5
    { t: 32.4, note: 78, dur: 4.2, gain: 0.2, pan: 0.1, kind: "harp" }, // F#5
    { t: 33.3, note: 74, dur: 4.2, gain: 0.21, pan: -0.05, kind: "harp" }, // D5
    { t: 33.6, note: 86, dur: 4.0, gain: 0.14, pan: 0.05, kind: "bell" }, // D6 shimmer resolve
  ];

  // Subtle background acoustic arpeggio pulse in Acts II & III for gentle forward motion
  const arpChords: Array<{ start: number; end: number; notes: number[] }> = [
    { start: 9.0, end: 13.5, notes: [55, 62, 66, 69] },
    { start: 13.5, end: 18.0, notes: [52, 59, 62, 66] },
    { start: 18.0, end: 22.5, notes: [48, 55, 59, 64] },
    { start: 22.5, end: 27.0, notes: [52, 59, 64, 67] },
  ];
  let seed = 3100;
  for (const ac of arpChords) {
    let idx = 0;
    for (let t = ac.start + 0.3; t < ac.end - 0.15; t += 0.6) {
      const note = ac.notes[idx % ac.notes.length]!;
      addPluckedString(
        left,
        right,
        t,
        midi(note),
        1.9,
        0.055,
        (idx % 2 === 0 ? -0.32 : 0.32),
        0.38,
        seed++,
      );
      idx++;
    }
  }

  for (let i = 0; i < melody.length; i++) {
    const m = melody[i]!;
    if (m.kind === "bell") {
      addCrystalBell(left, right, m.t, midi(m.note), m.dur, m.gain * 0.42, m.pan);
    } else {
      addPluckedString(
        left,
        right,
        m.t,
        midi(m.note),
        m.dur,
        m.gain,
        m.pan,
        m.kind === "guitar" ? 0.52 : 0.28,
        7000 + i * 43,
      );
    }
  }

  return encodeWavStereo(left, right, 1.05);
}

// ---------------------------------------------------------------------------
// 3. Track 3: 4 Distinct Biome Nature Ambiences (13s each for generous crossfades)
// ---------------------------------------------------------------------------

/** Act I: High-altitude arctic mountain wind with airy snow gusts. */
export function makeIceAmbience(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rngL = mulberry32(4101);
  const rngR = mulberry32(4102);
  const fL1 = new SvFilter();
  const fR1 = new SvFilter();
  const fL2 = new SvFilter();
  const fR2 = new SvFilter();

  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const gust = 0.55 + 0.45 * Math.sin(t * 0.55 + 0.3) * Math.sin(t * 0.23 + 1.1);
    const freq1 = 360 + 260 * gust;
    const freq2 = 980 + 520 * Math.pow(gust, 1.5);
    const nL = rngL() * 2 - 1;
    const nR = rngR() * 2 - 1;
    const lowL = fL1.step(nL, freq1, 1.8).bp * 0.16;
    const lowR = fR1.step(nR, freq1 * 1.03, 1.8).bp * 0.16;
    const whistleL = fL2.step(nL, freq2, 4.2).bp * 0.045 * gust;
    const whistleR = fR2.step(nR, freq2 * 0.98, 4.2).bp * 0.045 * gust;
    left[i] = lowL + whistleL;
    right[i] = lowR + whistleR;
  }
  return encodeWavStereo(left, right, 1.0);
}

/** Act II: Warm meadow breeze rustling leaves & grass + gentle distant morning songbirds! */
export function makeMeadowAmbience(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rngL = mulberry32(4201);
  const rngR = mulberry32(4202);
  const grassL = new SvFilter();
  const grassR = new SvFilter();
  const leafL = new SvFilter();
  const leafR = new SvFilter();

  // Soft sunlit grass & tree-canopy breeze
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const sway = 0.6 + 0.4 * Math.sin(t * 0.68 + 0.8);
    const nL = rngL() * 2 - 1;
    const nR = rngR() * 2 - 1;
    const bL = grassL.step(nL, 520 + 180 * sway, 1.1).bp * 0.1;
    const bR = grassR.step(nR, 540 + 180 * sway, 1.1).bp * 0.1;
    const rustleL = leafL.step(nL, 2400 + 600 * sway, 1.4).bp * 0.032 * sway;
    const rustleR = leafR.step(nR, 2550 + 600 * sway, 1.4).bp * 0.032 * sway;
    left[i] = bL + rustleL;
    right[i] = bR + rustleR;
  }

  // Gentle distant morning songbird phrases (sweet pure-tone FM warbles, soft & distant!)
  const birds: Array<{ t: number; f0: number; f1: number; dur: number; pan: number; amp: number; warble: number }> = [
    { t: 1.6, f0: 2780, f1: 3420, dur: 0.22, pan: -0.58, amp: 0.042, warble: 22 },
    { t: 1.92, f0: 3350, f1: 2920, dur: 0.26, pan: -0.58, amp: 0.036, warble: 16 },
    { t: 4.1, f0: 3120, f1: 3780, dur: 0.18, pan: 0.54, amp: 0.038, warble: 28 },
    { t: 4.38, f0: 3680, f1: 3150, dur: 0.24, pan: 0.54, amp: 0.034, warble: 18 },
    { t: 4.7, f0: 3250, f1: 3920, dur: 0.2, pan: 0.54, amp: 0.032, warble: 24 },
    { t: 7.3, f0: 2620, f1: 3220, dur: 0.24, pan: -0.42, amp: 0.038, warble: 19 },
    { t: 7.64, f0: 3180, f1: 2840, dur: 0.28, pan: -0.42, amp: 0.034, warble: 14 },
    { t: 9.8, f0: 3420, f1: 3960, dur: 0.19, pan: 0.48, amp: 0.036, warble: 26 },
    { t: 10.1, f0: 3820, f1: 3280, dur: 0.25, pan: 0.48, amp: 0.03, warble: 17 },
  ];
  for (const b of birds) {
    const start = Math.floor(b.t * RATE);
    const len = Math.min(n - start, Math.floor(b.dur * RATE));
    let phase = 0;
    for (let k = 0; k < len; k++) {
      const u = k / len;
      const env = Math.sin(u * Math.PI) * Math.min(1, u * 8) * Math.min(1, (1 - u) * 6);
      const freq = b.f0 + (b.f1 - b.f0) * smoothstep(0, 1, u) + Math.sin(2 * Math.PI * b.warble * (k / RATE)) * 95;
      phase += (2 * Math.PI * freq) / RATE;
      const sig = (Math.sin(phase) * 0.85 + Math.sin(phase * 2) * 0.12) * env * b.amp;
      addStereo(left, right, start + k, sig, b.pan);
    }
  }
  return encodeWavStereo(left, right, 1.0);
}

/** Act III: Hollow desert canyon wind through red-rock mesas + faint sand whisper. */
export function makeRockyAmbience(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rngL = mulberry32(4301);
  const rngR = mulberry32(4302);
  const cavL = new SvFilter();
  const cavR = new SvFilter();
  const sandL = new SvFilter();
  const sandR = new SvFilter();

  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const swell = 0.55 + 0.45 * Math.sin(t * 0.48 + 0.5);
    const nL = rngL() * 2 - 1;
    const nR = rngR() * 2 - 1;
    // Deep hollow canyon resonance (180-320 Hz)
    const cL = cavL.step(nL, 210 + 95 * swell, 3.4).bp * 0.16;
    const cR = cavR.step(nR, 235 + 95 * swell, 3.4).bp * 0.16;
    // Dry high desert sand whisper
    const sL = sandL.step(nL, 3600 + 800 * swell, 1.2).bp * 0.028 * swell;
    const sR = sandR.step(nR, 3850 + 800 * swell, 1.2).bp * 0.028 * swell;
    left[i] = cL + sL;
    right[i] = cR + sR;
  }
  return encodeWavStereo(left, right, 1.0);
}

/** Act IV: Serene nocturnal cosmic air + delicate distant crystal wind-harmonics. */
export function makeCosmicAmbience(durationSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rngL = mulberry32(4401);
  const rngR = mulberry32(4402);
  const airL = new SvFilter();
  const airR = new SvFilter();

  // Ethereal singing-crystal harmonic overtones drifting gently in stereo
  const crystalFreqs = [587.33, 880.0, 1108.73, 1479.98]; // D5, A5, C#6, F#6
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const nL = rngL() * 2 - 1;
    const nR = rngR() * 2 - 1;
    let l = airL.step(nL, 280, 1.2).lp * 0.08;
    let r = airR.step(nR, 290, 1.2).lp * 0.08;
    for (let k = 0; k < crystalFreqs.length; k++) {
      const f = crystalFreqs[k]!;
      const breath = Math.pow(0.5 + 0.5 * Math.sin(t * (0.45 + k * 0.19) + k * 1.7), 2.5);
      const tone = Math.sin(2 * Math.PI * f * t) * 0.014 * breath;
      const pan = Math.sin(t * 0.3 + k * 1.6) * 0.7;
      const p = ((pan + 1) * Math.PI) / 4;
      l += tone * Math.cos(p);
      r += tone * Math.sin(p);
    }
    left[i] = l;
    right[i] = r;
  }
  return encodeWavStereo(left, right, 1.0);
}

// ---------------------------------------------------------------------------
// 4. Track 4: Surface-Accurate Biome Footsteps Foley (synced to 0.60s steps!)
//    Act I: Crisp snow crunch  | Act II: Soft meadow grass swish
//    Act III: Dry canyon gravel | Act IV: Dusty lunar basalt + mineral shimmer
// ---------------------------------------------------------------------------

export function makeBiomeFootsteps(durationSec: number, stepPeriodSec: number): Buffer {
  const n = Math.ceil(durationSec * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rng = mulberry32(5505);

  let stepIdx = 0;
  for (let t = 0.06; t < durationSec - 0.5; t += stepPeriodSec) {
    const start = Math.floor(t * RATE);
    const biome = t < 8.8 ? 0 : t < 17.8 ? 1 : t < 26.8 ? 2 : 3;
    const altPan = stepIdx % 2 === 0 ? -0.08 : 0.08;
    const vel = 0.88 + rng() * 0.24; // Subtle natural human variation between steps!
    const fLow = new SvFilter();
    const fMid = new SvFilter();
    const fHi = new SvFilter();

    if (biome === 0) {
      // SNOW: Soft heel compression thud + crisp granular snow-crystal crunch
      const len = Math.min(n - start, Math.floor(0.22 * RATE));
      for (let k = 0; k < len; k++) {
        const dt = k / RATE;
        const thud = Math.sin(2 * Math.PI * (82 - dt * 210) * dt) * Math.exp(-dt / 0.025) * 0.16;
        // Granular crunch bursts peaking at 20-85ms as weight settles into snow
        const crunchEnv = Math.sin(Math.min(1, dt / 0.03) * Math.PI * 0.5) * Math.exp(-dt / 0.055);
        const grainMod = 0.55 + 0.45 * Math.sin(dt * 190 + stepIdx * 2.1);
        const raw = rng() * 2 - 1;
        const snowCrisp = fHi.step(raw, 3400 + rng() * 600, 1.4).bp * crunchEnv * grainMod * 0.34;
        const snowMid = fMid.step(raw, 1250, 1.1).bp * crunchEnv * 0.16;
        addStereo(left, right, start + k, (thud + snowCrisp + snowMid) * vel, altPan);
      }
    } else if (biome === 1) {
      // MEADOW GRASS: Muted soft earth thump + brushing blades of grass swish
      const len = Math.min(n - start, Math.floor(0.26 * RATE));
      for (let k = 0; k < len; k++) {
        const dt = k / RATE;
        const earth = Math.sin(2 * Math.PI * (68 - dt * 160) * dt) * Math.exp(-dt / 0.024) * 0.14;
        const swishEnv = Math.sin(Math.min(1, dt / 0.045) * Math.PI * 0.5) * Math.exp(-dt / 0.075);
        const raw = rng() * 2 - 1;
        const grass = fHi.step(raw, 2800, 1.3).bp * swishEnv * 0.18 + fMid.step(raw, 980, 1.0).bp * swishEnv * 0.1;
        addStereo(left, right, start + k, (earth + grass) * vel, altPan);
      }
    } else if (biome === 2) {
      // ROCKY CANYON GRAVEL: Crisp boot heel tap + dry crunch + tiny settling pebble clicks!
      const len = Math.min(n - start, Math.floor(0.26 * RATE));
      const pebbleTimes = [0.045 + rng() * 0.03, 0.095 + rng() * 0.045, 0.14 + rng() * 0.04];
      for (let k = 0; k < len; k++) {
        const dt = k / RATE;
        const tap = Math.sin(2 * Math.PI * (140 - dt * 520) * dt) * Math.exp(-dt / 0.014) * 0.16;
        const gritEnv = Math.exp(-dt / 0.036);
        const raw = rng() * 2 - 1;
        let pebbles = 0;
        for (let p = 0; p < pebbleTimes.length; p++) {
          const pdt = dt - pebbleTimes[p]!;
          if (pdt >= 0 && pdt < 0.015) {
            pebbles += (rng() * 2 - 1) * Math.exp(-pdt / 0.003) * 0.18;
          }
        }
        const stone = fMid.step(raw, 1950, 1.5).bp * gritEnv * 0.24 + fHi.step(pebbles, 4400, 1.8).bp * 0.55;
        addStereo(left, right, start + k, (tap + stone) * vel, altPan);
      }
    } else {
      // COSMIC LUNAR BASALT: Soft dusty crunch + whisper-quiet crystalline resonance
      const len = Math.min(n - start, Math.floor(0.28 * RATE));
      const chimeF = 1174.66 + (stepIdx % 3) * 293.66;
      for (let k = 0; k < len; k++) {
        const dt = k / RATE;
        const thud = Math.sin(2 * Math.PI * (72 - dt * 180) * dt) * Math.exp(-dt / 0.024) * 0.13;
        const dustEnv = Math.exp(-dt / 0.042);
        const dust = fLow.step(rng() * 2 - 1, 1600, 1.2).bp * dustEnv * 0.15;
        const shimmer = Math.sin(2 * Math.PI * chimeF * dt) * Math.exp(-dt / 0.095) * 0.018;
        addStereo(left, right, start + k, (thud + dust + shimmer) * vel, altPan);
      }
    }
    stepIdx++;
  }

  return encodeWavStereo(left, right, 1.0);
}

// ---------------------------------------------------------------------------
// 5. Track 5: World Transition Shimmer Swells & Shooting Star Celestial Whoosh
// ---------------------------------------------------------------------------

export function makeTransitionSwell(chordNotes: number[], seed: number): Buffer {
  const dur = 4.6;
  const n = Math.ceil(dur * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rngL = mulberry32(seed);
  const rngR = mulberry32(seed + 1);
  const fL = new SvFilter();
  const fR = new SvFilter();

  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const u = t / dur;
    // Smooth symmetrical breath peaking right at the transition midpoint (u = 0.5)
    const env = Math.pow(Math.sin(u * Math.PI), 1.7);
    const sweepFreq = 320 + 1800 * Math.pow(Math.sin(u * Math.PI), 1.4);
    const airL = fL.step(rngL() * 2 - 1, sweepFreq, 2.2).bp * 0.14 * env;
    const airR = fR.step(rngR() * 2 - 1, sweepFreq * 1.04, 2.2).bp * 0.14 * env;

    let harmL = 0;
    let harmR = 0;
    for (let k = 0; k < chordNotes.length; k++) {
      const f = midi(chordNotes[k]!);
      const s = Math.sin(2 * Math.PI * f * t + k * 0.9) * 0.032 * env;
      const pan = -0.5 + (k / Math.max(1, chordNotes.length - 1)) * 1.0;
      const p = ((pan + 1) * Math.PI) / 4;
      harmL += s * Math.cos(p);
      harmR += s * Math.sin(p);
    }
    left[i] = airL + harmL;
    right[i] = airR + harmR;
  }
  return encodeWavStereo(left, right, 1.0);
}

/** Shooting star celestial air streak + delicate stardust glitter tail (2.4s). */
export function makeShootingStarSfx(): Buffer {
  const dur = 2.4;
  const n = Math.ceil(dur * RATE);
  const left = new Float32Array(n);
  const right = new Float32Array(n);
  const rng = mulberry32(9909);
  const f = new SvFilter();

  // Airy high-altitude descending shimmer whoosh
  for (let i = 0; i < n; i++) {
    const t = i / RATE;
    const env = Math.sin(Math.min(1, t / 0.25) * Math.PI * 0.5) * Math.exp(-t / 0.55);
    const freq = 4200 * Math.exp(-t * 1.15) + 850;
    const streak = f.step(rng() * 2 - 1, freq, 3.2).bp * env * 0.22;
    const whistle = Math.sin(2 * Math.PI * (2400 - t * 650) * t) * Math.exp(-t / 0.38) * 0.035;
    left[i] = streak + whistle;
    right[i] = streak + whistle;
  }

  // Sparkling high stardust bell cascade trailing behind the meteor
  const sparkles = [86, 90, 93, 98, 95, 90]; // D6, F#6, A6, D7, B6, F#6
  for (let k = 0; k < sparkles.length; k++) {
    addCrystalBell(left, right, 0.12 + k * 0.11, midi(sparkles[k]!), 1.4, 0.055, -0.3 + k * 0.12);
  }

  return encodeWavStereo(left, right, 1.0);
}
