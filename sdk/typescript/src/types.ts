// The project file format. `dukcut schema` prints the authoritative version.

/** `"#rrggbb"`. */
export type Color = string;

/** A named easing curve. `in`, `out` and `in_out` are the cubic ones; `back` and `elastic` overshoot. */
export type Curve =
  | "linear"
  | "in"
  | "out"
  | "in_out"
  | "hold"
  | "in_sine"
  | "out_sine"
  | "in_out_sine"
  | "in_quad"
  | "out_quad"
  | "in_out_quad"
  | "in_cubic"
  | "out_cubic"
  | "in_out_cubic"
  | "in_quart"
  | "out_quart"
  | "in_out_quart"
  | "in_quint"
  | "out_quint"
  | "in_out_quint"
  | "in_expo"
  | "out_expo"
  | "in_out_expo"
  | "in_circ"
  | "out_circ"
  | "in_out_circ"
  | "in_back"
  | "out_back"
  | "in_out_back"
  | "in_elastic"
  | "out_elastic"
  | "in_out_elastic"
  | "in_bounce"
  | "out_bounce"
  | "in_out_bounce";

/**
 * How a value moves from one keyframe to the next: a named curve, a cubic
 * bezier `[x1, y1, x2, y2]` as in CSS (x1 and x2 from 0 to 1; y outside 0..1
 * overshoots), a damped spring that lands on the next key at its time
 * (`bounce` 0 to 0.9, default 0.3), or `count` equal jumps.
 */
export type Ease =
  | Curve
  | [number, number, number, number]
  | { kind: "spring"; bounce?: number }
  | { kind: "steps"; count: number };

export interface Key<T> {
  /** Seconds from the start of the clip. */
  t: number;
  v: T;
  ease?: Ease;
}

/** A fixed value, or keyframes in increasing time order. */
export type Animated<T> = T | Key<T>[];

/** Uniform size multiplier, or `[x, y]` per axis; negative values mirror that axis. */
export type Scale = number | [number, number];

export interface Text {
  /** Id of one of the project's `styles`: its fields apply wherever this text leaves them out (or sets them to `null`). */
  style?: string;
  /** The words. Line breaks are kept; long lines wrap. May be left out when `words` is given: they are then shown one after the other. */
  content?: string;
  /** Letter height as a fraction of the canvas height. Default 0.06. */
  size?: number;
  color?: Animated<Color>;
  /** A family with a weight and style (`"Inter Bold"`, `"Inter 600 Italic"`), found among the project's fonts then the installed ones, or a .ttf/.otf file relative to the project file. */
  font?: string;
  align?: "left" | "center" | "right";
  /** Widest a line may be, as a fraction of the canvas width. Default 0.9. */
  max_width?: number;
  /** Color of a box behind the text. */
  background?: Color;
  background_opacity?: number;
  /** Width of a contour around the letters, as a fraction of `size`. */
  outline?: number;
  outline_color?: Color;
  /** A part of `content` drawn in `highlight_color` (default `#ffd400`). */
  highlight?: string;
  highlight_color?: Color;
  /** Distance between lines as a multiple of `size`. */
  line_height?: number;
  /**
   * Extra space between letters as a fraction of `size` (`0.05` = 5%; negative tightens), -0.5 to 1.
   * Not inside a letter and its marks, not after a line's last letter, not between joined Arabic
   * letters. Ligatures are off while it is not 0. Default 0.
   */
  letter_spacing?: number;
  /** A shadow under the letters and their outline (not the box): `true` for a soft drop shadow, `false` for none. */
  shadow?: boolean | TextShadow;
  /** `tabular`: every digit 0-9 as wide; `proportional`: the font's widths. Tabular with a `number`, else proportional. */
  digits?: "proportional" | "tabular";
  /** Parts of the text with a style of their own and, for captions, when each is said. Found in `content` in order. */
  words?: Word[];
  /** Styles timed `words` as they are said. `{}` draws the word being said in yellow. */
  karaoke?: Karaoke;
  /**
   * A number written into `content` where it says `{#}`, as it is on each frame: a counter, a
   * percentage, a countdown or a timer. `content` may be left out to show it alone. A word (without
   * times) may hold the `{#}` to style the number; not with timed `words` (captions).
   */
  number?: TextNumber;
  /**
   * How its letters, words or lines come in at the start of the clip and go out at its end, one
   * after another. Laid out once; each unit moves from its own place. `{}` turns off a style's.
   * Not with `words` or `number`.
   */
  animate?: TextAnimate;
}

/** How a text comes in (`in`) and goes out (`out`) unit by unit. */
export interface TextWave {
  by?: "letter" | "word" | "line";
  /** Seconds per cycle and phase delay in seconds per unit. */
  period: number;
  delay?: number;
  /** Peak displacements in em units, clockwise degrees and relative scale. */
  offset?: [number, number];
  rotation?: number;
  scale?: number;
}

export interface TextAnimate {
  wave?: TextWave;
  cursor?: boolean;
  /** From the start of the clip. */
  in?: TextReveal;
  /** Ending on the clip's last frame; written like `in`, it plays the entrance backward. */
  out?: TextReveal;
}

/** Shorthands for the fields of a {@link TextMotion}. */
export type TextRevealPreset = "typewriter" | "pop" | "rise" | "fade";

/** An entrance or an exit: a preset, or its fields (those left out are the `preset`'s, or `fade`'s). */
export type TextReveal = TextRevealPreset | TextMotion;

export interface TextMotion {
  /** The preset whose fields apply where this leaves them out. */
  preset?: TextRevealPreset;
  /** `letter` (a cursive script's joined word stays whole), `word` or `line`. */
  by?: "letter" | "word" | "line";
  /** Seconds the whole entrance or exit takes, first unit starting to last arriving. */
  duration?: number;
  /** Share of `duration` spent starting units one after another, 0 (together) to 1 (each at once, in turn). */
  stagger?: number;
  /** Which unit moves first. `forward` for `in`, `backward` for `out` by default. */
  order?: "forward" | "backward" | "center" | "random";
  /** Which `random` order; the same seed gives the same order. Default 0. */
  seed?: number;
  ease?: Ease;
  /** Opacity a unit comes from (and goes to), 0 to 1. */
  opacity?: number;
  /** `[right, down]` a unit comes from, in multiples of `size`, each -4 to 4. */
  offset?: [number, number];
  /** Size a unit grows from, as a multiple of its own, 0 to 4. */
  scale?: number;
  /** Degrees clockwise a unit turns from, -360 to 360. */
  rotation?: number;
}

/** A number in a text clip, fixed or animated, and how it is written. */
export interface TextNumber {
  /** The value; seconds in a time form. Keyframes with eases like any animated property. */
  value: Animated<number>;
  /** Digits after the decimal mark, always all written. Default 0, at most 6. */
  decimals?: number;
  /** Between groups of three digits: `","`, `"."`, `" "`. None by default. */
  separator?: string;
  /** Before the decimals. Default `"."`. */
  decimal_mark?: string;
  /** The fewest digits of the whole part (of the first field in a time form), zeros in front. At most 12. */
  pad?: number;
  /** `auto` (default): a minus below zero; `always`: also a plus above zero. */
  sign?: "auto" | "always";
  /** `plain` (default), `compact` (`1.2K`, `3.4M`), or seconds as `mm:ss` or `h:mm:ss`. */
  form?: "plain" | "compact" | "mm:ss" | "h:mm:ss";
  /** `nearest` (default, halves away from zero), `down` or `up`. */
  round?: "nearest" | "down" | "up";
}

/**
 * A look for text clips, defined once in the project's `styles` and used with `text.style`: any of the
 * fields of `text` that say how it looks. A clip's text takes those it does not set itself; `karaoke` is
 * taken whole, and only by clips whose words have times.
 */
export interface TextStyle {
  size?: number;
  /** Can be animated: keyframe times are seconds of each clip that uses the style. */
  color?: Animated<Color>;
  /** A family with a weight and style (`"Inter Bold"`, `"Inter 600 Italic"`), found among the project's fonts then the installed ones, or a .ttf/.otf file relative to the project file. */
  font?: string;
  align?: "left" | "center" | "right";
  max_width?: number;
  background?: Color;
  background_opacity?: number;
  outline?: number;
  outline_color?: Color;
  highlight_color?: Color;
  line_height?: number;
  letter_spacing?: number;
  shadow?: boolean | TextShadow;
  digits?: "proportional" | "tabular";
  karaoke?: Karaoke;
  /** Taken whole by clips with no `animate` of their own and without `words` or `number`. */
  animate?: TextAnimate;
}

/** A shadow under a text's letters, measured in fractions of its `size`. With `offset` `[0, 0]`, a glow. */
export interface TextShadow {
  /** Default black. */
  color?: Color;
  /** 0 to 1. Default 0.6. */
  opacity?: number;
  /** `[right, down]` as fractions of the letter height, each -1 to 1, rounded to whole pixels. Default `[0.05, 0.05]`. */
  offset?: [number, number];
  /** How far its edge fades, as a fraction of the letter height, 0 (hard) to 1. Default 0.1. */
  blur?: number;
}

/** A word of a caption, or any part of a text with a style of its own. */
export interface Word {
  /** As it is written in `content`, matched exactly. */
  text: string;
  /** Seconds from the start of the clip when it begins to be said. With `end`, on every word or none. */
  start?: number;
  /** Seconds from the start of the clip when it has been said. */
  end?: number;
  color?: Color;
  /** Letter height as a multiple of the text's `size`, 0.25 to 4. Default 1. */
  size?: number;
  /** Color of a rounded box behind this part. */
  background?: Color;
  /**
   * Its own font, named like the text's `font`: a family with weight and style
   * (`"Inter Black"`), or a font file relative to the project. The text's font when omitted.
   */
  font?: string;
}

/** How a caption's words look as they are said. */
export interface Karaoke {
  /** Letters of the word being said. Default `#ffd400`. */
  active_color?: Color;
  /** Color of a rounded box behind the word being said. */
  active_background?: Color;
  /** Size of the word being said, as a multiple of its own, 0.5 to 2. Default 1. */
  active_scale?: number;
  /** Letters of the words already said; the text's color when omitted. */
  spoken_color?: Color;
  /** Letters of the words still to come; the text's color when omitted. */
  unspoken_color?: Color;
  /** Opacity of the words still to come; 0 builds the line up word by word. Default 1. */
  unspoken_opacity?: number;
  /** How each word comes in when it starts to be said; words with one are hidden until then. Default `none`. */
  entrance?: "none" | "pop" | "fade";
  /** Seconds the entrance takes. Default 0.15. */
  entrance_duration?: number;
}

export interface Shape {
  /** `line` and `arrow` go through `points`; `path` fills SVG path data; `polygon` and `star` are regular, with `sides` sides or points. Default `rect`. */
  kind?: "rect" | "ellipse" | "line" | "arrow" | "path" | "polygon" | "star";
  /** Width and height as fractions of the canvas width and height. For `rect`, `ellipse`, `polygon`, `star` and `path` (the last three keep their proportions inside it). Can be animated. */
  size?: Animated<[number, number]>;
  /** Default white. Not with `gradient`. */
  color?: Animated<Color>;
  /** Opacity of the interior fill, 0 (clear, outline only) to 1 (default). Can be animated. */
  fill_opacity?: Animated<number>;
  /** Fills the shape with a gradient instead of `color`. */
  gradient?: Gradient;
  /** Corner rounding of a rectangle, a polygon or a star, as a fraction of the canvas height. Can be animated. */
  radius?: Animated<number>;
  /** Width of a border drawn inside the edge, as a fraction of the canvas height. Can be animated. */
  outline?: Animated<number>;
  /** Default black. */
  outline_color?: Color;
  /** The points of a `line` or an `arrow`, in the coordinates of `position`: `[-1, -1]` is the canvas's top-left corner. An arrow points at the last one. */
  points?: [number, number][];
  /** Thickness of a `line` or an `arrow`, as a fraction of the canvas height. Default 0.01. Can be animated. */
  width?: Animated<number>;
  /** Where along a `line`, `arrow`, or closed shape's `outline` the stroke starts, 0 (default) to 1. Can be animated. */
  trim_start?: Animated<number>;
  /** Where along a `line`, `arrow`, or closed shape's `outline` the stroke ends, 0 to 1 (default). Can be animated. */
  trim_end?: Animated<number>;
  /** Shifts the trimmed stroke window along the path (wraps around closed outlines). Default 0. Can be animated. */
  trim_offset?: Animated<number>;
  morph_to?: string;
  /** Match closed contours by arc length, even with different SVG commands. */
  morph_auto?: boolean;
  morph?: Animated<number>;
  marker_radius?: number;
  /** SVG path data (the `d` of a `<path>`) that a `path` fills. */
  path?: string;
  /** The part of the path's coordinates that `size` holds: `[x, y, width, height]`, like an SVG `viewBox`. The box around the path when omitted. */
  view?: [number, number, number, number];
  fill_rule?: FillRule;
  /** Sides of a `polygon` (default 6) or points of a `star` (default 5), 3 to 100. */
  sides?: number;
  /** A `star`'s inner corners' distance from its middle as a fraction of its points', above 0 and below 1. Default 0.4. */
  inner?: number;
}

/**
 * A fill that goes from one color to the next across the box of what it
 * fills: `{stops: ["#ff512f", "#dd2476"]}` runs from top to bottom. Every
 * number and color can be animated (the output background's too); the
 * number of stops cannot.
 */
export interface Gradient {
  /** Default `linear`. */
  kind?: "linear" | "radial";
  /** Direction of a `linear` gradient in degrees clockwise from up, as in CSS: 180 (default) top to bottom, 90 left to right. Can be animated. */
  angle?: Animated<number>;
  /** Center of a `radial` gradient as fractions of the box. Default `[0.5, 0.5]`. Can be animated. */
  center?: Animated<[number, number]>;
  /** Where a `radial` gradient reaches its last stop, as a fraction of the box from `center`. The farthest corner when omitted. Can be animated. */
  radius?: Animated<number>;
  /** Two or more, in order. */
  stops: GradientStop[];
}

/**
 * `"#rrggbb"`, or a stop with its place (0–1, spread evenly when omitted)
 * and opacity (default 1). A moving `at` behind the stop ahead is held at
 * that stop's place, as in CSS.
 */
export type GradientStop = Color | { at?: Animated<number>; color: Animated<Color>; opacity?: Animated<number> };

/** Which parts of a path that overlaps itself are filled, as in SVG. */
export type FillRule = "nonzero" | "evenodd";

/** Whose sound a visualizer shows: exactly one of `track` and `clip`. */
export interface Listen {
  /** Id of a track of the same timeline: its sound alone, ducked as it is heard. */
  track?: string;
  /** Id of a clip of the same timeline: its sound alone, with its volume and fades. */
  clip?: string;
}

/** Pictures that follow the sound, drawn like a shape in a box of `size`. Never changes the sound. */
export interface Visualizer {
  /** `bars` (default): the spectrum; `waveform`: loudness along a stretch of time; `level`: loudness now, one value. */
  kind?: "bars" | "waveform" | "level";
  /** Whose sound: one track or one clip. The whole mix when omitted, before `loudness` and `limiter`. */
  source?: Listen;
  /** Width and height as fractions of the canvas. Default `[0.8, 0.25]`. */
  size?: [number, number];
  /** `bottom` (default of `bars`), `center` (default of `waveform`) or `radial` (default of `level`, a disc). */
  layout?: "bottom" | "center" | "radial";
  /** Bars, 1 to 512: default 32 for `bars`, 64 for `waveform`. Not for `level`. */
  count?: number;
  /** The part of each bar's room left empty, 0 to 0.9. Default 0.3 (0 for `level`). */
  gap?: number;
  /** Round ends. Default true. */
  round?: boolean;
  /** Default white. Not with `gradient`. */
  color?: Animated<Color>;
  /** A gradient over the whole box instead of `color`. */
  gradient?: Gradient;
  /** Lowest frequency `bars` show, in Hz. Default 50. */
  low?: number;
  /** Highest frequency `bars` show, in Hz. Default 12000. */
  high?: number;
  /** The quietest sound that shows, dB under a full-scale sine, -120 to -6. Default -60. */
  floor_db?: number;
  /** Makes the sound look louder by this many dB, -60 to 60. Default 0. */
  gain_db?: number;
  /** Seconds to rise to a louder sound, 0 to 2. Default 0.03. */
  attack?: number;
  /** Seconds to fall back, 0 to 2. Default 0.3. */
  release?: number;
  /** A scrolling `waveform` of the last this many seconds; the whole clip's when omitted. */
  seconds?: number;
  /** Color of what a whole-clip `waveform` has played. `color` when omitted. */
  played_color?: Color;
  /** Opacity of what a whole-clip `waveform` has still to play, 0 to 1. Default 0.4. */
  unplayed_opacity?: number;
  /** Where a `radial` layout starts, as a fraction of its radius, 0 to below 1. Default 0.5. */
  inner?: number;
}

/** Shows only the part of a clip's picture inside a shape. Sizes are fractions of that picture. */
export interface Mask {
  kind?: "rect" | "ellipse" | "path";
  /** Default `[1, 1]`: the whole picture. A `path` keeps its proportions inside it. */
  size?: Animated<[number, number]>;
  /** Center offset from the picture's center: `[1, 1]` is its bottom-right corner. */
  position?: Animated<[number, number]>;
  /** Corner rounding of a `rect`, as a fraction of the picture's height. */
  radius?: Animated<number>;
  /** Width of a soft edge, as a fraction of the picture's height. */
  feather?: Animated<number>;
  /** SVG path data (the `d` of a `<path>`). */
  path?: string;
  view?: [number, number, number, number];
  fill_rule?: FillRule;
  /** Shows what is outside the shape instead. */
  invert?: boolean;
}

/** A soft shadow cast by what a clip draws. Lengths are fractions of the canvas height at scale 1. */
export interface Shadow {
  /** Default black. */
  color?: Color;
  /** Default 0.5. */
  opacity?: number;
  /** `[right, down]`, default `[0, 0.01]`. Keeps its direction when the clip turns. */
  offset?: [number, number];
  /** Softness, like a CSS shadow's blur radius. Default 0.01; 0 is sharp. */
  blur?: number;
}

/**
 * Color correction of what a clip draws, applied in this order. Every value
 * can be animated; the defaults leave the picture as it is.
 */
export interface Grade {
  /** Added to R'G'B', from -1 to 1: 0.1 lightens by a tenth of black to white. Default 0. */
  brightness?: Animated<number>;
  /** Spreads R'G'B' from mid gray (above 1) or draws it in (below 1), 0 to 4. Default 1; 0 is flat gray. */
  contrast?: Animated<number>;
  /** Above 1 lightens the mid tones, below darkens them; black and white stay. 0.1 to 10, default 1. */
  gamma?: Animated<number>;
  /** 0 is black and white, 2 twice as vivid; 0 to 4, default 1. */
  saturation?: Animated<number>;
  /** Degrees around the color wheel: 120 takes red toward green. Default 0. */
  hue?: Animated<number>;
  /** White balance, -1 (cooler, blue) to 1 (warmer, orange). Default 0. */
  temperature?: Animated<number>;
  /** White balance, -1 (green) to 1 (magenta). Default 0. */
  tint?: Animated<number>;
  /** Tone curves, after the settings above. */
  curves?: Curves;
  /** A `.cube` LUT, applied last. */
  lut?: Lut;
}

/** A curve's `[input, output]` points, each 0 to 1, inputs rising, at least two. */
export type CurvePoints = [number, number][];

/**
 * Tone curves on R'G'B': smooth, monotone between points (never
 * overshooting), level outside the first and last. `master` applies first,
 * then each component's own. Omitted curves change nothing. Each can be
 * animated: keyframes whose values are whole curves with the same number
 * of points, mixed point by point.
 */
export interface Curves {
  master?: Animated<CurvePoints>;
  r?: Animated<CurvePoints>;
  g?: Animated<CurvePoints>;
  b?: Animated<CurvePoints>;
}

/** A 3D or 1D LUT from a `.cube` file, on full-range BT.709 R'G'B'. */
export interface Lut {
  /** The `.cube` file, relative to the project file. */
  path: string;
  /** How much of its change to apply, 0 to 1. Default 1. */
  intensity?: Animated<number>;
}

/** Filters over what a clip draws, after its color correction, in this order. Every value can be animated. */
/**
 * Filters over a clip's picture, after its color correction, in this
 * order: `lens`, `displace`, `rgb_split`, `sharpen`, `glow`, `vignette`,
 * `blur`, `directional_blur`, `zoom_blur`, `spin_blur`, `pixelate`,
 * `posterize`, `glitch`, `scan_lines`, `grain`. The defaults leave the
 * picture as it is; an effect written as an object is on once given, with
 * typical settings by default. Lengths are fractions of the canvas height
 * at scale 1; angles are degrees clockwise.
 */
export interface Effects {
  /** Bends the picture like a lens, -1 to 1: positive bulges (barrel, fisheye), negative pinches. Footage keeps the frame covered; text and shapes are never cut. Default 0. */
  lens?: Animated<number>;
  /** Smooth 2D turbulent displacement: hand-drawn line boil, heat shimmer, or organic edge wobble. */
  displace?: Displace;
  /** Red and blue pulled apart. */
  rgb_split?: RgbSplit;
  /** Crisper detail, 0 to 4: 0.5 is gentle, 1 strong. Default 0. */
  sharpen?: Animated<number>;
  /** Bright parts give off a soft light. */
  glow?: Glow;
  /** Darkens toward the corners, 0 to 1: 1 turns them black. Default 0. */
  vignette?: Animated<number>;
  /** Softness as a fraction of the canvas height at scale 1, like `shadow.blur`; 0 to 0.5. Default 0. */
  blur?: Animated<number>;
  /** Streaks along one direction, like fast motion. */
  directional_blur?: DirectionalBlur;
  /** Streaks outward from a point, like a fast zoom. */
  zoom_blur?: ZoomBlur;
  /** Whirls about a point, like a fast turn. */
  spin_blur?: SpinBlur;
  /** A mosaic: the side of a block as a fraction of the canvas height at scale 1, 0 to 0.5; each block is the mean of what it covers. Blocks are laid out from the middle of the clip's mask (or picture), so they move with it. Default 0. */
  pixelate?: Animated<number>;
  /** Reduces tonal gradation into discrete bands for a graphic, cel-shaded, or painterly illustration look. */
  posterize?: Posterize;
  /** Bands torn sideways with their colors pulled apart, and damaged blocks, in a pattern that jumps every `hold` frames. */
  glitch?: Glitch;
  /** Darkens every other band of lines like a CRT or VHS, 0 to 1: 1 takes half the light out of the dark ones. Bands are 1/540 of the canvas height. Default 0. */
  scan_lines?: Animated<number>;
  /** Film grain, different on every frame; applies last. */
  grain?: Grain;
}

/** Film grain: fine noise, strongest in the midtones, other on every frame of the clip (a frozen picture still shimmers). */
export interface Grain {
  /** Strength, 0 to 1: 0.15 barely there, 0.3 fine film grain, 0.6 heavy, 1 very coarse. Default 0.3. */
  amount?: Animated<number>;
  /** Grain size, 0 to 0.02 of the canvas height at scale 1 (0.002 is about two pixels at 1080p); 0 makes every pixel its own, as sensor noise. Default 0.002. */
  size?: Animated<number>;
  /** How much of it is color, 0 to 1. Default 0. */
  chroma?: Animated<number>;
  /** How much less of it in blacks and whites than in midtones, 0 to 1: 0 is even, as sensor noise. Default 0.8. */
  response?: Animated<number>;
  /** Frames each grain pattern is held, 0 to 60: 1 (default) changes every frame, 0 stays static like paper stock, 2 or 3 boils. */
  hold?: number;
  /** Another number gives other grain of the same character. Default 0. */
  seed?: number;
  /** Seconds into the noise at the clip's start; set by edits that trim the clip's start. Default 0. */
  phase?: number;
}

/** Painterly or graphic tonal quantization per R'G'B' channel. */
export interface Posterize {
  /** Number of tonal steps per channel, 2 to 64. Default 6. */
  levels?: Animated<number>;
  /** Smoothness of transitions between adjacent bands, 0 (crisp graphic steps, default) to 1 (soft gouache transitions). */
  softness?: Animated<number>;
  /** Mix with the original picture, 0 (off) to 1 (full effect, default). */
  amount?: Animated<number>;
}

/** Organic 2D turbulent displacement for line boil, heat haze or water ripple. */
export interface Displace {
  /** Maximum displacement distance, 0 to 0.2 of the canvas height at scale 1. Default 0.008. */
  amount?: Animated<number>;
  /** Wavelength of the displacement noise, 0.002 to 1 of the canvas height at scale 1. Default 0.06. */
  size?: Animated<number>;
  /** Continuous evolution rate in cycles per second, 0 to 20. Default 0. */
  speed?: number;
  /** Frames each displacement pattern is held, 0 to 60: 0 evolves smoothly or stays static, 3 or 4 gives hand-drawn line boil. Default 0. */
  hold?: number;
  /** Another number gives another pattern of the same character. Default 0. */
  seed?: number;
  /** Seconds into the displacement at the clip's start; set by edits. Default 0. */
  phase?: number;
}

/** Digital damage driven by `amount`. */
export interface Glitch {
  /** How much, 0 to 1: 0.15 a flicker of bad signal, 0.5 a clear glitch, 1 a wreck. Animate it for a hit. Default 0.5. */
  amount?: Animated<number>;
  /** Frames each pattern is held, 1 to 60: 1 changes it every frame, 2 or 3 stutters. Default 2. */
  hold?: number;
  /** How far red and blue part on a torn band, 0 to 1, as a share of how far it moves. Default 0.5. */
  split?: Animated<number>;
  /** How many blocks are flattened or smeared, 0 to 1, along with `amount`. Default 0.5. */
  blocks?: Animated<number>;
  /** Another number gives another pattern. Default 0. */
  seed?: number;
  /** Seconds into the pattern at the clip's start; set by edits. Default 0. */
  phase?: number;
}

/** Red moved along `angle` and blue the opposite way; green stays. */
export interface RgbSplit {
  /** How far each moves, 0 to 0.1 of the canvas height. Default 0.005. */
  amount?: Animated<number>;
  /** Red's direction in degrees clockwise from pointing right. Default 0. */
  angle?: Animated<number>;
}

/** What is brighter than `threshold`, blurred by `radius`, screened back on by `amount`. */
export interface Glow {
  /** Strength, 0 to 4. Default 0.6. */
  amount?: Animated<number>;
  /** Spread, 0 to 0.5 of the canvas height, like `blur`. Default 0.03. */
  radius?: Animated<number>;
  /** How bright a pixel's brightest R'G'B' component must be to glow, 0 to 1. Default 0.6. */
  threshold?: Animated<number>;
}

/** A box blur along one direction, `amount` long, centred on each point. */
export interface DirectionalBlur {
  /** Streak length, 0 to 0.5 of the canvas height. Default 0.05. */
  amount?: Animated<number>;
  /** Direction in degrees clockwise from pointing right. Default 0. */
  angle?: Animated<number>;
}

/** A blur along lines through `center`: each point streaks toward it. */
export interface ZoomBlur {
  /** How far toward the center, as a fraction of each point's distance from it, 0 to 1. Default 0.2. */
  amount?: Animated<number>;
  /** Offset from the picture's center, -1 to 1 each way; `[1, 1]` is the bottom-right corner. Default `[0, 0]`. */
  center?: Animated<[number, number]>;
}

/** A blur along circles about `center`. */
export interface SpinBlur {
  /** Degrees of arc each point sweeps, half each way, 0 to 90. Default 8. */
  angle?: Animated<number>;
  /** Offset from the picture's center, -1 to 1 each way; `[1, 1]` is the bottom-right corner. Default `[0, 0]`. */
  center?: Animated<[number, number]>;
}

/**
 * How a clip's picture combines with what is beneath it, on R'G'B' from 0
 * to 1, component by component, mixed in by its transparency and opacity.
 * `normal` (the default) covers it.
 */
export type BlendMode = "normal" | "multiply" | "screen" | "overlay" | "soft_light" | "darken" | "lighten" | "add" | "difference";

/**
 * Makes the parts of a picture whose chroma is close to `color`'s
 * transparent: a green or blue screen. Applies before the mask and
 * everything else. Every number can be animated.
 */
export interface ChromaKey {
  /** The screen's color. Default `#00b140` (green); `#0047bb` is a usual blue. */
  color?: Color;
  /** Chroma distance from `color` within which a pixel is removed, 0 to 1. Default 0.15. */
  tolerance?: Animated<number>;
  /** How much farther it fades back in: the matte's soft edge, 0 to 1. Default 0.1. */
  softness?: Animated<number>;
  /** How much of the screen's cast to take out of what is kept, 0 to 1. Default 0.5. */
  spill?: Animated<number>;
}

/** Makes the dark (or, with `keep: "dark"`, the bright) parts of a picture transparent. */
export interface LumaKey {
  /** `bright` (default) removes what is dark, `dark` removes what is bright. */
  keep?: "bright" | "dark";
  /** How close to black (or white) a pixel may be and still be removed entirely, 0 to 1. Default 0.1. */
  threshold?: Animated<number>;
  /** How much farther it fades back in: the soft edge, 0 to 1. Default 0.2. */
  softness?: Animated<number>;
  /** Takes the black (or white) out of the colors of what is left partly transparent. Default true. */
  unmultiply?: boolean;
}

/** A track matte: the clip shows only where another video track draws. */
export interface Matte {
  /** Id of a video track of the same timeline; its clips are drawn only as this matte. */
  track: string;
  /** `alpha` (default): where the track covers; `luma`: its brightness times where it covers. */
  from?: "alpha" | "luma";
  /** Shows the clip where the matte does not let it through instead. */
  invert?: boolean;
}

/**
 * Jitters a clip's picture like a shaken camera (on an adjustment clip,
 * everything beneath it) about where `position`, `rotation` and `scale` put
 * it: smooth noise, the same for the same moment of the clip. `{}` is a
 * typical shake. What a moved picture leaves bare shows what is beneath.
 */
export interface Shake {
  /** The most it moves each way, 0 to 0.5 of the canvas height; about a third of that on average. Default 0.02. */
  amount?: Animated<number>;
  /** About how many times a second it changes direction, 0.1 to 60. Default 12. Cannot be animated. */
  frequency?: number;
  /** The most it turns each way, in degrees, 0 to 45. Default 0. */
  rotation?: Animated<number>;
  /** The most it grows or shrinks, 0 to 0.5 of its size: 0.05 zooms between 0.95 and 1.05 times. Default 0. */
  scale?: Animated<number>;
  /** Another integer gives another shake of the same character. Default 0. */
  seed?: number;
  /** Seconds into the shake at the clip's start; trimming its head and splitting set it so the shake stays in place. Default 0. */
  phase?: number;
}

/**
 * Blurs what moves during each frame along the way it moves, as a camera's
 * open shutter would: what the clip moves (`scale`, `position`, `rotation`,
 * `shake`; on an adjustment clip, everything beneath it) and, with
 * `footage`, what moves inside a video, found by optical flow. `{}` blurs
 * both at film's half-frame shutter.
 */
export interface MotionBlur {
  /** How long the shutter is open, as a fraction of the time between frames, centred on the frame: 0 (none) to 2. Default 0.5 (a 180° shutter); 1 streaks each thing the whole way between frames. */
  shutter?: Animated<number>;
  /** Also blur the motion inside a video's own footage (costs a motion estimate per source frame). Default true. */
  footage?: boolean;
}

/**
 * Marks an adjustment clip, `{}`: it draws nothing and applies its `scale`,
 * `position`, `rotation`, `shake`, `grade` and `effects` to what the tracks
 * beneath it show, inside its `mask`, mixed by its `opacity` and fades.
 */
export interface Adjustment {}

/** Which way a wipe's edge or a sliding picture moves. Default `left`: the new picture comes in from the right. */
export type Direction = "left" | "right" | "up" | "down";

/**
 * How a clip takes over from the clip that ends where it starts, on the same
 * track. `duration` is in seconds, centred on the cut: both clips play on
 * into their spare source for half of it. The sound crosses over too.
 */
export type Transition =
  | { kind: "dissolve"; duration: number }
  /** Through a color, default black. */
  | { kind: "dip"; duration: number; color?: Color }
  /** An edge moving in `direction` uncovers the new picture; optional `softness` (0 to 1) feathers the edge. */
  | { kind: "wipe"; duration: number; direction?: Direction; softness?: number }
  /** The new picture slides in over the old one. */
  | { kind: "slide"; duration: number; direction?: Direction }
  /** The new picture pushes the old one out. */
  | { kind: "push"; duration: number; direction?: Direction }
  /**
   * The old picture zooms in (or `out`) ever faster, blurred along its
   * motion; the new one takes over mid-zoom and slows to rest. `shutter`:
   * how much of a frame the move is blurred over, 0 to 2, default 1.5.
   */
  | { kind: "zoom"; duration: number; zoom?: "in" | "out"; shutter?: number }
  /** A whip pan in `direction`, streaked by its motion. `shutter` as for `zoom`. */
  | { kind: "whip"; duration: number; direction?: Direction; shutter?: number }
  /**
   * Both pictures turn about the center by `angle` degrees in all (default
   * 360, negative for counter-clockwise, at most 1440 either way), blurred
   * along the turn. `shutter` as for `zoom`.
   */
  | { kind: "spin"; duration: number; angle?: number; shutter?: number };

export interface Atmosphere {
  /** Shadow samples per atmospheric ray, 1–16. Zero selects eight. */
  scattering_samples?: number;
  /** Single scattering strength in air, 0–4. */
  scattering?: number;
  horizon: Animated<Color>;
  density: Animated<number>;
  sun?: Animated<number>;
}

export interface Indirect {
  /** Linear RGB tolerance for early termination of glossy rays, 0–1. Zero disables. */
  reflection_tolerance?: number;
  /** Glossy rays per shading point, 0 or 1 keeps mirror tracing, maximum 16. */
  reflection_samples?: number;
  /** Surface probe spacing in world units. Zero samples each shading point. */
  spacing?: number;
  /** Early stopping tolerance in linear light, from 0 (off) to 1. */
  adaptive?: number;
  occlusion?: Animated<number>;
  bounce?: Animated<number>;
  reflections?: Animated<number>;
  radius: number;
  samples?: number;
}

export interface PointLight {
  shadows?: boolean;
  position: Animated<[number, number]>;
  depth: Animated<number>;
  color: Animated<Color>;
  intensity: Animated<number>;
  radius: number;
}

export interface Environment {
  /** Equirectangular Radiance RGBE file, relative to the project. */
  path: string;
  intensity?: Animated<number>;
  /** Horizontal rotation in degrees. */
  rotation?: Animated<number>;
  /** Show the panorama behind geometry. Defaults to false. */
  background?: boolean;
}

export interface Lighting {
  environment?: Environment;
  /** Directional shadow filter radius in atlas texels, 0–8. */
  shadow_softness?: number;
  indirect?: Indirect;
  atmosphere?: Atmosphere;
  points?: PointLight[];
  direction?: [number, number, number];
  color?: Animated<Color>;
  intensity?: Animated<number>;
  ambient?: Animated<number>;
  sky?: Animated<Color>;
  ground?: Animated<Color>;
  shadows?: boolean;
  bloom?: Animated<number>;
  bloom_threshold?: Animated<number>;
  exposure?: Animated<number>;
  highlight_rolloff?: Animated<number>;
}

export interface Material {
  /** Dielectric transmission (0–1). Keep object opacity at 1 for solid glass. */
  transmission?: Animated<number>;
  /** Index of refraction, 1–3. Default 1.5. */
  ior?: number;
  clearcoat?: Animated<number>;
  clearcoat_roughness?: number;
  /** Signed GGX stretch along the surface UV axes, from -1 to 1. */
  anisotropy?: number;
  roughness?: Animated<number>;
  metallic?: Animated<number>;
  emission?: Animated<number>;
  rim?: Animated<number>;
  rim_color?: Animated<Color>;
  shader?: ShaderNode[];
}

export type ShaderNode =
  | { op: "uv" }
  | { op: "time" }
  | { op: "texture" }
  | { op: "fresnel" }
  | { op: "value"; value: Animated<number> }
  | { op: "color"; color: Animated<Color> }
  | { op: "sin"; input: number }
  | { op: "noise"; input: number }
  | { op: "add"; a: number; b: number }
  | { op: "multiply"; a: number; b: number }
  | { op: "mix"; a: number; b: number; amount: number };

export interface ForceField {
  center: Point3;
  radius: number;
  attraction?: number;
  swirl?: number;
}

export type Collider =
  | { kind: "floor"; y: number }
  | { kind: "sphere"; center: Point3; radius: number };

export interface Dynamics {
  fields?: ForceField[];
  colliders?: Collider[];
  restitution?: number;
  friction?: number;
  spring?: number;
}

export interface Cloth {
  columns: number;
  rows: number;
  pin: "top" | "corners" | "left";
  duration: number;
  gravity: Point3;
  wind?: Point3;
  colliders?: Collider[];
}

export interface Emitter {
  /** Emit only this many particles, starting at local time zero at the given rate. */
  burst?: number;
  dynamics?: Dynamics;
  seed: number;
  rate: number;
  life: number;
  radius: number;
  velocity?: [number, number, number];
  gravity?: [number, number, number];
  spread?: [number, number, number];
  drag?: number;
}

export interface Fog {
  color: Animated<Color>;
  density: Animated<number>;
  rays?: Animated<number>;
}

export interface Follow {
  lag?: number;
  target: number;
  limit: number;
}

export interface Action {
  index: number;
  start?: number;
  end?: number;
  speed?: number;
  repeat?: boolean;
  blend_with?: number;
  blend?: Animated<number>;
}

export interface Scene {
  /** Linear RGBA tolerance for selective shutter and lens sampling, 0–1. Zero disables. */
  temporal_tolerance?: number;
  /** Joint shutter and subpixel samples. 0 disables, 2–16 enables. */
  temporal_samples?: number;
  pixel_shading?: boolean;
  focus?: Focus;
  follow?: Follow;
  time_offset?: number;
  fog?: Fog;
  lighting?: Lighting;
  camera?: Camera;
  objects: Object3d[];
}

export interface DistanceRange {
  near: number;
  far: number;
  fade?: number;
}

export interface Spring {
  from: Point3;
  delay?: number;
  frequency: number;
  damping: number;
}

export interface Instance {
  spring?: Spring;
  offset: Point3;
  scale?: Point3;
  yaw?: number;
}

export interface Lod {
  min_pixels?: number;
  simplify_below?: number;
  proxy?: Mesh;
}

export interface Deform {
  /** Degrees around Y per unit of local height. */
  twist?: Animated<number>;
  /** Sinusoidal displacement along local Z, before twist. */
  amplitude?: Animated<number>;
  /** Cycles per local X unit, default 1. */
  frequency?: Animated<number>;
  /** Phase in turns. */
  phase?: Animated<number>;
}

export interface Object3d {
  cloth?: Cloth;
  deform?: Deform;
  instances?: Instance[];
  lod?: Lod;
  normal_map?: string;
  metallic_roughness?: string;
  visibility?: DistanceRange;
  parent?: number;
  action?: Action;
  material?: Material;
  kind: "sphere" | "box" | "plane" | "mesh" | "glb" | "water" | "particles";
  emitter?: Emitter;
  size?: [number, number, number];
  position?: Animated<[number, number]>;
  depth?: Animated<number>;
  tilt?: Animated<[number, number]>;
  rotation?: Animated<number>;
  color?: Animated<Color>;
  opacity?: Animated<number>;
  wire?: Animated<number>;
  wire_color?: Animated<Color>;
  double_sided?: boolean;
  mesh?: Mesh;
  glb?: string;
  texture?: string;
}

export interface Mesh {
  vertices: [number, number, number][];
  triangles: [number, number, number][];
  normals?: [number, number, number][];
  uv?: [number, number][];
}

export interface Camera {
  path?: CameraPath;
  orbit?: Orbit;
  focal_mm?: Animated<number>;
  sensor_height_mm?: number;
  position?: Animated<[number, number]>;
  depth?: Animated<number>;
  tilt?: Animated<[number, number]>;
  fov?: Animated<number>;
  near?: number;
}

export interface Plane {
  /** Sort adjacent participating planes far to near on every frame. */
  depth_sort?: boolean;
  depth?: Animated<number>;
  tilt?: Animated<[number, number]>;
  camera?: Camera;
}

/** What every clip can set, whatever it shows. */
export interface Placement {
  plane?: Plane;
  /** Unique among all clips. Made up when omitted. */
  id?: string;
  /** Size multiplier, or `[x, y]` per axis; negative values mirror that axis. */
  scale?: Animated<Scale>;
  /** Center offset from the canvas center: `[1, 1]` is the bottom-right corner. */
  position?: Animated<[number, number]>;
  /** Pivot for `scale` and `rotation`, relative to the picture's center: `[-1, -1]` is top-left, `[0, 0]` center, `[1, 1]` bottom-right. */
  anchor?: Animated<[number, number]>;
  opacity?: Animated<number>;
  /** Degrees clockwise about the clip's `anchor` (its center by default). */
  rotation?: Animated<number>;
  /** Jitters the picture like a shaken camera, about where it is placed. */
  shake?: Shake;
  /** Blurs what moves during each frame; takes the place of `output.motion_blur`, and `{ shutter: 0 }` turns that off here. */
  motion_blur?: MotionBlur;
  mask?: Mask;
  shadow?: Shadow;
  grade?: Grade;
  effects?: Effects;
  /** Seconds. */
  fade_in?: number;
  /** Seconds. */
  fade_out?: number;
  /** How it comes in from the clip right before it on its track. */
  transition?: Transition;
  /** How its picture combines with what is beneath it. Default `normal`. */
  blend?: BlendMode;
  /** Free text about the clip: intent, a to-do. Changes nothing rendered. */
  note?: string;
}

export interface Clip extends Placement {
  scene?: Scene;
  /** Id of the asset to play. A clip has exactly one of `asset`, `text`, `shape`, `visualizer`, `composition` and `adjustment`. */
  asset?: string;
  text?: Text;
  shape?: Shape;
  /** Bars, a waveform or a level that follow the sound. */
  visualizer?: Visualizer;
  /** Id of the composition to play as one unit: this clip's placement, look, fades and gain apply to all of it. */
  composition?: string;
  /** Values for the composition's `params`, by name. */
  params?: Record<string, string>;
  /** Makes it an adjustment clip, which changes what is beneath it. */
  adjustment?: Adjustment;
  /** Keys out a color of the picture of an asset or a composition. */
  chroma_key?: ChromaKey;
  /** Keys out the dark (or bright) parts of the picture of an asset or a composition, after `chroma_key`. */
  luma_key?: LumaKey;
  /** Shows the picture only where another video track of the same timeline draws, at the same moment. That track is then never drawn itself. */
  matte?: Matte;
  /** Where the clip begins on the timeline, in seconds. */
  start: number;
  /** Offset into the asset or composition where playback begins, in seconds. */
  in?: number;
  /** Seconds. */
  duration: number;
  /** Source seconds played per timeline second: 2 is twice as fast, 0.5 half speed, 0 a freeze frame of `in`, -1 backwards (the same stretch, `in` to `in + duration × |speed|`, from its end down to `in`). Default 1; otherwise 0.1 to 10 or -10 to -0.1. Keyframes (all 0.1 to 10, or all -10 to -0.1) make a speed ramp. */
  speed?: Animated<number>;
  /** `keep` (default) stretches the sound and keeps its pitch; `shift` resamples it, so pitch follows speed. */
  pitch?: "keep" | "shift";
  /** How pictures are made where source and output frames do not line up one to one (slow or fast motion, a source of another frame rate): `nearest` (default) shows the source frame on screen, repeating or skipping frames; `blend` mixes the two frames around each moment, and averages the frames an output frame spans (at most 8) when faster; `flow` follows the motion between the two frames around each moment, so a moving thing shows once, part of the way along, and averages as `blend` when faster. Assets only; no effect on images and freeze frames. */
  frames?: "nearest" | "blend" | "flow";
  /** Part of the picture of the asset or composition to show: `[x, y, width, height]` fractions. */
  crop?: Animated<[number, number, number, number]>;
  fit?: "contain" | "cover" | "stretch";
  /** Rounds the picture's corners, as a fraction of the canvas height at scale 1. */
  radius?: Animated<number>;
  gain_db?: Animated<number>;
  mute?: boolean;
  /** Plays the asset over and over for the clip's whole `duration`, starting again from its beginning past its end (`in` is where the first pass starts). Moving pictures only; a looping clip plays no sound. */
  loop?: boolean;
  /** Sound processing of the clip's own sound: denoise, channels, filters, EQ, gate, compressor, pan. */
  audio?: ClipAudio;
  /** Markers on moments of the clip's source, in seconds of its asset or composition (like `in`): they move with the clip, hide while trimmed away and go with the half that shows them when it is split. */
  markers?: Marker[];
}

/**
 * A named moment (`duration` 0) or stretch, with an optional note. On the
 * project or a composition, `at` is seconds of that timeline; on a clip,
 * seconds of the clip's source. `@id` refers to it wherever a time is taken.
 */
export interface Marker {
  /** Unique among all markers of the project, those of compositions and clips included. Letters, digits and `_`. */
  id: string;
  at: number;
  /** Seconds it spans from `at`. Default 0: a moment. */
  duration?: number;
  note?: string;
  /** The title of a chapter of the rendered file that starts here, running to the next chapter or the end. */
  chapter?: string;
}

/**
 * A time in an edit operation: seconds, or a marker reference such as
 * `"@hook_end"`, `"@b_roll.end"` or `"@hook_end+0.5"`.
 */
export type At = number | string;

/** A stretch in an edit operation: `[start, end]`, or `"@id"` for a marker that spans one (or `"@a:@b"`). */
export type Span = [At, At] | string;

/** One band of a parametric EQ (RBJ cookbook biquad). */
export interface EqBand {
  /** `peak` (default) boosts or cuts around `freq`; `low_shelf` everything below it; `high_shelf` everything above. */
  kind?: "peak" | "low_shelf" | "high_shelf";
  /** Hz: the center of a peak, the corner of a shelf. Below half the sample rate. */
  freq: number;
  /** Boost (positive) or cut (negative), -24 to 24. */
  gain_db: number;
  /** Width of a peak, steepness of a shelf, 0.05 to 20. Default 0.707. */
  q?: number;
}

/** A noise gate: while the sound stays below `threshold_db` it is lowered by `range_db`. It does not remove noise under the sound it lets through. */
export interface Gate {
  /** Peak level in dBFS below which it closes, -100 to 0. Default -50. */
  threshold_db?: number;
  /** How much it lowers the sound when closed, -100 to 0. Default -40. */
  range_db?: number;
  /** Seconds to open. Default 0.002. */
  attack?: number;
  /** Seconds it stays open after the sound falls below the threshold. Default 0.1. */
  hold?: number;
  /** Seconds to close after the hold. Default 0.15. */
  release?: number;
}

/** A stereo-linked compressor on the peak level. `{}` suits speech. */
export interface Compressor {
  /** dBFS above which it lowers the sound, -60 to 0. Default -20. */
  threshold_db?: number;
  /** dB in above the threshold per dB out, 1 to 20. Default 3. */
  ratio?: number;
  /** Seconds to lower the sound. Default 0.01. */
  attack?: number;
  /** Seconds to come back up. Default 0.15. */
  release?: number;
  /** Gain added afterwards, 0 to 30 dB. Default 0. */
  makeup_db?: number;
  /** Width of the soft knee in dB, 0 (hard) to 24. Default 6. */
  knee_db?: number;
}

/**
 * Lowers a steady background noise (hiss, hum, a fan) under and between
 * the words, from a profile measured once on the clip's source. `{}` suits
 * a voice.
 */
export interface Denoise {
  /** 0 (off) to 1: the noise comes down by up to `amount` x 40 dB. Above about 0.7 speech starts to sound thin. Default 0.5. */
  amount?: number;
  /** `[start, end]` seconds of the source that hold only the noise. Default: the quietest tenth of the source. */
  profile?: [number, number];
}

/** Echoes every `time` seconds, each `feedback` times the last; they ring on past a clip's end. */
export interface Delay {
  /** Seconds between echoes, 0.01 to 5. Default 0.25. */
  time?: number;
  /** Each echo's level next to the one before, 0 to 0.95. Default 0.35. */
  feedback?: number;
  /** 0 (dry only) to 1 (echoes only): dry at `1 - mix`, the first echo at `mix`. Default 0.3. */
  mix?: number;
  /** Echoes alternate left and right. Default false. */
  ping_pong?: boolean;
}

/** An algorithmic reverb, stereo and deterministic; its tail rings on past a clip's end. `{}` is a small room. */
export interface Reverb {
  /** 0 (dry only) to 1 (reverb only): dry at `1 - mix`. Default 0.15. */
  mix?: number;
  /** Seconds to die away by 60 dB (RT60), 0.1 to 10. Default 0.6. */
  decay?: number;
  /** 0 (bright) to 1 (dark): how much faster the highs die away. Default 0.5. */
  damping?: number;
  /** Seconds before the reverb starts, 0 to 0.5. Default 0.01. */
  pre_delay?: number;
}

/** The filters, EQ, gate and compressor that clips and tracks both have. */
interface AudioFilters {
  /** Cuts below this many Hz, 12 dB per octave. */
  highpass?: number;
  /** Cuts above this many Hz, 12 dB per octave. */
  lowpass?: number;
  eq?: EqBand[];
  gate?: Gate;
  compressor?: Compressor;
  /**
   * Seconds the sound crosses over, centred on where it cuts. On a track:
   * at every hard cut between its clips (0.01 hides a click), shorter where
   * the source runs out. On a clip: from the clip before it, whatever the
   * picture does. 0 to 10; default 0.
   */
  crossfade?: number;
}

/** Sound processing of a track's summed sound, in this order, then `delay` and `reverb`. Each part is off when omitted. */
export interface TrackAudio extends AudioFilters {
  delay?: Delay;
  reverb?: Reverb;
}

/** The gain curve of a fade or crossfade. */
export type FadeCurve = "linear" | "equal_power" | "s_curve" | "exp" | "log";
/**
 * Which channels of its source a clip plays: as recorded (a source of more
 * than two channels mixed down to stereo), one of them on both sides, their
 * average, or swapped; or channels of the source picked by number from 1 or
 * by name: one plays it on both sides, two play as left and right.
 */
export type Channels =
  | "stereo"
  | "left"
  | "right"
  | "mono"
  | "swap"
  | SourceChannel
  /** One or two: left, then right. */
  | SourceChannel[];

/** A channel of a source: its number from 1, or its name where the source's layout names it. `surround_*` are the side channels where there are, else the back ones. */
export type SourceChannel =
  | number
  | "front_left"
  | "front_right"
  | "center"
  | "lfe"
  | "surround_left"
  | "surround_right"
  | "back_left"
  | "back_right";

/**
 * Sound processing of a clip: `denoise`, `channels`, then the filters, EQ,
 * gate and compressor, then the clip's gain, fades, crossfade and transition, then `pan`.
 */
export interface ClipAudio extends AudioFilters {
  /** Default `stereo`. */
  channels?: Channels;
  /** The audio stream of the asset played, by its number from 1 (`dukcut probe` lists them); its main one when omitted. Clips that play an asset only. */
  stream?: number;
  /** Clips that play an asset only. */
  denoise?: Denoise;
  /** Balance from -1 (left only) to 1 (right only); the side panned away from is lowered. Default 0. */
  pan?: Animated<number>;
  /** Seconds the clip's sound starts before its picture at the cut from the clip before it (a J-cut); negative, that clip's sound goes on under this one (an L-cut). -30 to 30; default 0. */
  split?: number;
  /** Shape of the sound's fades and of the crossfade into this clip. Default: linear fades; crossfades linear within one recording, equal power otherwise. */
  curve?: FadeCurve;
}

export type TrackKind = "video" | "audio";

/** Lowers a track while other tracks have sound, e.g. music under a voice. */
export interface Duck {
  /** Ids of the tracks whose sound lowers this one. */
  under: string[];
  /** How much lower, in dB. Negative; default -12. */
  amount_db?: number;
  /** RMS level in dBFS above which those tracks count as playing. Default -40. */
  threshold_db?: number;
  /** Seconds to go down, ending as they begin. Default 0.1. */
  attack?: number;
  /** Seconds it stays down after they fall quiet. Default 0.25. */
  hold?: number;
  /** Seconds to come back up after the hold. Default 0.5. */
  release?: number;
}

export interface Track {
  id: string;
  kind: TrackKind;
  duck?: Duck;
  /** Sound processing of the track's summed sound, after each clip's own and before ducking. */
  audio?: TrackAudio;
  /** Free text about the track. Changes nothing rendered. */
  note?: string;
  /** Language of the captions on the track, e.g. `es`. Changes nothing rendered. */
  language?: string;
  clips: Clip[];
}

/** Keeps every sample of the mix at or below a ceiling. */
export interface Limiter {
  /** dBFS, 0 or below. Default -1. */
  ceiling_db?: number;
  /** Seconds the gain takes to recover after a peak. Default 0.1. */
  release?: number;
}

export interface Output {
  width: number;
  height: number;
  /** A number, or an exact fraction such as `"30000/1001"`. */
  fps: number | string;
  sample_rate?: number;
  /** `"transparent"` renders overlays: kept in ProRes 4444 (`.mov`), VP9 (`.webm`) and PNG frames. */
  background?: Color | Gradient | "transparent";
  /** Off when omitted, unless `loudness` is set. `{}` uses the defaults. */
  limiter?: Limiter;
  /** Integrated loudness to bring the mix to, in LUFS, e.g. -14. Turns the limiter on. */
  loudness?: number;
  /** Channels of the rendered sound: `stereo` (default) or `mono`, half the sum of the mix's left and right, before `loudness` and the limiter. */
  channels?: "stereo" | "mono";
  /** Motion blur for every clip on a video track without its own `motion_blur`. Off when omitted. */
  motion_blur?: MotionBlur;
}

/**
 * A reusable block with a timeline of its own, from 0 to the end of its last
 * clip: a lower third, an intro, a group. As large as the output and
 * transparent where its clips draw nothing. Clips play it with `composition`.
 */
export interface Composition {
  /** Words that change from one use to the next, each with its default. Text inside shows one with `${name}`. */
  params?: Record<string, string>;
  /** Bottom to top. They cannot duck. */
  tracks: Track[];
  /** Markers of the composition's own timeline, in its seconds. */
  markers?: Marker[];
  /** Free text about the composition. Changes nothing rendered. */
  note?: string;
}

/** A media file the project uses. */
export interface Asset {
  /** Draw just this SVG id with its ancestors, preserving the document viewBox. */
  svg_layer?: string;
  /** Relative to the project file. A numbered image sequence has `%d` or `%04d` in its file name: `frames/shot_%04d.png` plays `shot_0001.png`, `shot_0002.png`, ... from the lowest number present. May be left out when `url` is given, until `dukcut fetch` writes it. */
  path?: string;
  /** An `https://` (or `http://`) address `dukcut fetch` downloads the file from. A render never downloads: until fetched, the project does not validate (`asset_not_fetched`). */
  url?: string;
  /** The SHA-256 (64 hex digits) the file from `url` must have; `dukcut fetch` prints it. */
  sha256?: string;
  /** What the file was when last seen, written by `dukcut fetch` and `dukcut relink --remember`: how `dukcut relink` recognizes it after a move. */
  fingerprint?: Fingerprint;
  /** Frames per second of an image sequence; the project's `fps` when omitted. Only for a sequence. */
  fps?: number | string;
  /** A transcript of what is said in it (`dukcut transcribe` writes one), relative to the project file. Changes nothing rendered. */
  transcript?: string;
}

/** What a media file was when last seen. */
export interface Fingerprint {
  /** Size in bytes. */
  size: number;
  /** SHA-256 of its first and last megabyte (all of it under two). */
  ends: string;
  /** Its length in milliseconds, when it plays. */
  duration_ms?: number;
  /** Its streams, e.g. `video 1920x1080, audio 2ch`. */
  streams?: string;
}

export interface Project {
  version: 1;
  output: Output;
  assets: Record<string, Asset>;
  compositions?: Record<string, Composition>;
  /** Looks for text clips by id, used by any text clip (those of compositions included) with `text.style`. */
  styles?: Record<string, TextStyle>;
  /** Font folders and files, relative to the project file, searched for fonts named by family after the `fonts` folder beside it and before the installed fonts. */
  fonts?: string[];
  /** Bottom to top: later video tracks draw over earlier ones. */
  tracks: Track[];
  /** Named moments and stretches of the timeline. They follow cuts and ripple edits. */
  markers?: Marker[];
  /** Free text about the project, for whoever works on it next. Changes nothing rendered. */
  note?: string;
  /** How `dukcut check` treats the project. Changes nothing rendered. */
  check?: CheckSettings;
  /** The project at other sizes, by name, for `--variant NAME`. */
  variants?: Record<string, Variant>;
  /** Tags written into the rendered file. Nothing is written that is not set here. */
  metadata?: Metadata;
}

/** What the rendered file says about itself, written as container tags of the same names. */
export interface Metadata {
  title?: string;
  artist?: string;
  comment?: string;
  /** Written as given, e.g. `"2026"` or `"2026-11-29"`. */
  date?: string;
  copyright?: string;
}

/** The project at another size: its whole picture fitted into `width` × `height`, after its `ops` change a copy of it. */
export interface Variant {
  /** Even number of pixels. */
  width: number;
  /** Even number of pixels. */
  height: number;
  /** Another frame rate; the project's when omitted. */
  fps?: number | string;
  /** `cover` (the default) fills the canvas and crops; `contain` shows it all with `background` around it. */
  fit?: "cover" | "contain";
  /** With `cover`, the point of the picture kept in view, `[x, y]` fractions of it; `[0.5, 0.5]` by default. Keyframes are in timeline seconds (the `reframe` edit writes them). */
  focus?: Animated<[number, number]>;
  /** Around the picture with `contain`, and wherever the project shows its own background. */
  background?: Color | Gradient;
  /** Ids of tracks drawn straight onto the variant's canvas, over the fitted picture, in its coordinates. */
  overlay?: string[];
  /** Edit operations applied in order to a copy of the project before it is fitted. */
  ops?: Op[];
  /** Free text about the variant. Changes nothing rendered. */
  note?: string;
}

/** Settings of `dukcut check` for one project. */
export interface CheckSettings {
  /** Findings not to report: a code (`"jump_cut"`), or a code and a clip or track id (`"upscaled:logo"`). */
  ignore?: string[];
}

/** The `fields` of a `set_*` operation on a `T`: its fields, each replaced whole (`null` resets it), and dotted names, `"text.font"`, that set one field inside an object and keep the rest. */
export type Fields<T> = { [K in keyof T | `${string}.${string}`]?: K extends keyof T ? T[K] | null : unknown };

/** One change to a project, for `Dukcut.edit`. `dukcut schema --ops` describes them. Times are timeline seconds or marker references (`At`). */
export type Op =
  /** `path` or `url` (or both): a url is downloaded by `dukcut fetch`. */
  | { op: "add_asset"; id: string; path?: string; transcript?: string; fps?: number | string; url?: string; sha256?: string }
  /** `{"transcript": null}` removes the transcript. */
  | { op: "set_asset"; id: string; fields: { path?: string; transcript?: string | null; fps?: number | string | null; url?: string | null; sha256?: string | null; fingerprint?: Fingerprint | null } }
  | { op: "remove_asset"; id: string }
  | { op: "add_track"; id: string; kind: TrackKind; index?: number; composition?: string }
  | { op: "remove_track"; id: string }
  | { op: "add_clip"; track: string; clip: Clip }
  | { op: "remove_clip"; clip: string; ripple?: boolean }
  | { op: "move_clip"; clip: string; start?: At; track?: string }
  | { op: "trim"; clip: string; head?: number; tail?: number; ripple?: boolean }
  | { op: "split"; clip: string; at: At; new_id?: string }
  /** Sets fields of `clip`, or of every clip of `track` (exactly one of the two). */
  | { op: "set"; clip?: string; track?: string; fields: Fields<Clip> }
  | { op: "set_track"; track: string; fields: Fields<Omit<Track, "id" | "clips">> }
  | { op: "set_output"; fields: Fields<Output> }
  | { op: "cut"; start: At; end: At }
  /** Several `[start, end]` ranges in times from before the edit; joined where they overlap and cut latest first. */
  | { op: "cut_ranges"; ranges: Span[] }
  | { op: "add_composition"; id: string; params?: Record<string, string> }
  | { op: "remove_composition"; id: string }
  | { op: "set_composition"; composition: string; fields: { params?: Record<string, string> | null; note?: string | null } }
  /** Defines a look for text clips; they use it with `text.style`. */
  | { op: "add_style"; id: string; fields?: TextStyle }
  /** Sets fields of a style as `set` does: whole replacement, `null` removes, dotted names reach inside (`"karaoke.active_color"`). Every clip that uses it changes with it. */
  | { op: "set_style"; style: string; fields: Fields<TextStyle> }
  /** Removes a style no clip uses. */
  | { op: "remove_style"; id: string }
  /** Moves clips into a new composition and leaves one clip (`clip`, default the composition's id) playing it. */
  | { op: "group"; clips: string[]; composition: string; clip?: string; track?: string }
  /** On the project's timeline, a composition's, or a clip (kept in seconds of its source). `at` and `duration` are timeline seconds either way. */
  | { op: "add_marker"; id: string; at: At; duration?: number; note?: string; chapter?: string; clip?: string; composition?: string }
  | { op: "remove_marker"; id: string }
  /** Moves, lengthens, renames or re-notes a marker; `note: ""` removes the note. */
  | { op: "set_marker"; id: string; at?: At; duration?: number; note?: string; chapter?: string; rename?: string }
  /** `{"note": null}` removes the project's note. */
  | { op: "set_project"; fields: { note?: string | null; check?: CheckSettings | null; metadata?: Metadata | null; fonts?: string[] | null } }
  /** Marks a clip's beats (bars by default when told apart, else every 4th beat) as markers on that clip: `bar_3`, `beat_12`. Replaces the clip's markers with the same prefix. */
  | { op: "mark_beats"; clip: string; what?: BeatPick; every?: number; prefix?: string; range?: Span }
  /** Rolling edits that move each cut of `track` (or at the edges of `clips`) to the frame nearest a beat of clip `of` within `within` seconds (default 0.25). */
  | { op: "snap"; track?: string; clips?: string[]; of: string; to?: BeatPick; every?: number; within?: number }
  /** Cuts the silences inside what `track` (or `clips`; by default every track that does not duck) plays, as `cut_ranges` would, leaving `keep` seconds (default 0.15) at each side. Silences shorter than `min` (default 0.5) stay; below `threshold_db` (default -35) is silence. */
  | { op: "cut_silences"; track?: string; clips?: string[]; min?: number; keep?: number; threshold_db?: number; range?: Span }
  /** Holds the clips of `track` (or the one `clip`) that play in `range` `scale` times larger (default 1.15) as `scale` keyframes: in over `ramp` seconds (default 0.2, 0 a hard punch) ending at the start of `range`, back over `out` (default `ramp`) from its end. `to` is the point of the canvas to push in on, which stays put (default the clip's centre). */
  | { op: "punch_in"; track?: string; clip?: string; range: Span; scale?: number; ramp?: number; out?: number; to?: [number, number]; ease?: Ease; ease_out?: Ease }
  /** Hides `region` (a mask on the canvas; its keyframes are seconds from the start of the stretch) for `range`, or as long as `clip` shows with its transitions: adds an adjustment clip (id `censor`, `censor2`, … or `id`) on a new track on top (or `track`) that pixelates (default), blurs or covers it in everything beneath. `amount` is the block side or blur radius in canvas heights (default an eighth, or a quarter, of the region's shorter side). A `feather` is added outside the region. */
  | { op: "censor"; clip?: string; range?: Span; region: Mask; how?: "pixelate" | "blur" | "cover"; amount?: number; track?: string; id?: string }
  /** Glues `clip` (or its mask, `property: "mask"`) to a point of the footage of clip `target`: `point` on the canvas at `at`, followed through the footage, written as position keys. */
  | { op: "follow"; clip: string; target: string; at: At; point: [number, number]; offset?: [number, number]; property?: "position" | "mask"; range?: Span; size?: number; tolerance?: number }
  /** Takes the shake out of a clip's footage, as position, rotation and scale keys combined with its own. `strength` 0 to 1 (0.7), `crop` "auto" or a zoom. */
  | { op: "stabilize"; clip: string; strength?: number; crop?: "auto" | number }
  /** Keeps the subject of the footage in the frame of `variant` (its `focus` keys), or without one in the project's canvas (each clip's `position` keys), shot by shot: held while the subject stays, panned when it walks, cut when it jumps. `smooth` 0 to 1 (0.5). */
  | { op: "reframe"; variant?: string; clips?: string[]; track?: string; smooth?: number }
  /** Lines up `clips` that recorded the same moment by their sound: all but the `reference` (the first by default) move (`adjust: "in"` changes what they play instead), to the frame with the rest in `in`. Or, with `asset`, `with` and `track`, every clip of `asset` gets a clip of `with` on `track`. Refused below `min_confidence` (0.4) unless `force`; `drift` also corrects clock drift with a `speed`. */
  | { op: "sync"; clips?: string[]; reference?: string; asset?: string; with?: string; track?: string; adjust?: "start" | "in"; mute?: "none" | "others" | "reference"; min_confidence?: number; force?: boolean; drift?: boolean };

/** Which moments of a clip's rhythm an edit or `beats` uses. */
export type BeatPick = "beats" | "bars" | "accents" | "onsets";

/** The rhythm of a media file, as `dukcut analyze` reports it, in seconds of the file. */
export interface Rhythm {
  /** Beats per minute; null when there is no steady pulse. */
  tempo: number | null;
  /** 0 to 1: about 0.5 and up for music with a clear pulse, under 0.2 for none. */
  confidence: number;
  /** Slowest and fastest local tempo, when it changes by more than a few percent. */
  tempo_range: [number, number] | null;
  /** Beats in a bar, when bars could be told apart. */
  meter: number | null;
  beats: { time: number; strength: number; bar?: number; position?: number }[];
  onsets: { time: number; strength: number; accent: boolean }[];
}

/** What is said in one media file, as `dukcut transcribe` writes it. `dukcut schema --transcript` describes it. */
export interface Transcript {
  version: 1;
  /** As the tool that made it names the language, usually a code such as `en`. */
  language?: string;
  /** What made it, e.g. `whisper.cpp ggml-base.en.bin`. */
  origin?: string;
  /** The people who speak, by the id segments name them with. */
  speakers?: Record<string, TranscriptSpeaker>;
  segments: TranscriptSegment[];
}

export interface TranscriptSpeaker {
  /** How subtitles and dialogues name them; the id otherwise. */
  name?: string;
  /** Color of their captions, `#rrggbb`, unless a style says it. */
  color?: string;
  /** The project's text style their captions use. */
  style?: string;
}

export interface TranscriptSegment {
  /** Seconds in the media file. */
  start: number;
  end: number;
  text: string;
  /** Who says it: an id of `speakers`, or any id. */
  speaker?: string;
  /** The speaker is a guess (overlapping speech, channels too close). */
  speaker_unsure?: boolean;
  words?: TranscriptWord[];
}

export interface TranscriptWord {
  /** With the punctuation that follows it. */
  text: string;
  /** Seconds in the media file. */
  start: number;
  end: number;
  /** From 0 to 1, when the recognizer gives one. */
  probability?: number;
  /** Times guessed from the segment's, not measured. */
  estimated?: boolean;
}

/** Something wrong with a project or an edit, and often how to fix it. */
export interface Issue {
  code: string;
  /** JSON pointer into the project, when the problem has a place. */
  path: string;
  message: string;
  hint?: string;
}

export interface Summary {
  tracks: number;
  clips: number;
  duration: number;
  frames: number;
  width: number;
  height: number;
  fps: number | string;
}

export type Point3 = [number, number, number];
export type Cubic3 = [Point3, Point3, Point3, Point3];

export interface CameraPath {
  segments: Cubic3[];
  progress: Animated<number>;
}

export interface Orbit {
  target: Point3;
  radius: Animated<number>;
  azimuth: Animated<number>;
  elevation: Animated<number>;
}

export interface Focus {
  /** Aperture blades. 0 is circular, 3–16 is polygonal. */
  blades?: number;
  distance?: Animated<number>;
  target?: number;
  f_stop: Animated<number>;
  samples?: number;
}
