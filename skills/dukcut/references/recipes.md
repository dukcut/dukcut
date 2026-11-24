# Recipes

## Remove the silences from a recording

```sh
dukcut analyze talk.mp4 --no-scenes --json
# {"duration": 61.2, "silences": [{"start": 4.1, "end": 6.3}, {"start": 20.0, "end": 23.5}], "scenes": []}
```

With the whole file as one clip starting at 0, timeline times equal source
times. Cut each silence, last one first so earlier times stay valid, and
leave a little air (0.15 s here) on each side:

```sh
dukcut edit project.json '[{"op":"cut","start":20.15,"end":23.35},{"op":"cut","start":4.25,"end":6.15}]'
dukcut sheet project.json -o cuts.png --cuts
```

`cut` removes the range from every track, music and overlays included. Do
the cutting first and add music, titles and logos afterwards.

## Subtitles

```sh
dukcut subtitles project.json subs.srt --preview subs.png
```

Each subtitle becomes a text clip on the `subs` track, with a dark box
behind it. Move them with `--y`, resize with `--size`, shift their timing
with `--offset`. Run `dukcut check` afterwards: a long line at a large size
can reach the edge.

dukcut does not transcribe speech. Without an `.srt` file, say so.

## Lower third

A band, and a name over it, on two tracks above the footage:

```json
{"id": "band", "kind": "video", "clips": [
  {"id": "band", "shape": {"size": [0.5, 0.16], "color": "#101418", "radius": 0.03},
   "start": 1, "duration": 4, "opacity": 0.85, "fade_out": 0.3,
   "position": [{"t": 0, "v": [-1.6, 0.7], "ease": "out"}, {"t": 0.4, "v": [-0.42, 0.7]}]}]},
{"id": "names", "kind": "video", "clips": [
  {"id": "name", "text": {"content": "Ana Ruiz\nProduct lead", "size": 0.05, "align": "left"},
   "start": 1.4, "duration": 3.6, "position": [-0.42, 0.7], "fade_in": 0.2, "fade_out": 0.3}]}
```

## Logo in a corner

```json
{"id": "logo", "asset": "logo", "start": 0, "duration": 60, "scale": 0.12, "position": [0.85, -0.8], "opacity": 0.9}
```

`logo` is a PNG asset with transparency, on a track above the footage.
The image is first fitted to the canvas, then multiplied by `scale`, so
`0.12` makes it at most 12% of the canvas wide and high.

## Tilted sticker over a card

A white card with a dark border, a slightly turned PNG sticker on top that
wobbles once, and soft shadows under both so they lift off the footage:

```json
{"id": "card", "shape": {"size": [0.8, 0.22], "color": "#ffffff", "radius": 0.02, "outline": 0.006, "outline_color": "#101418"},
 "start": 1, "duration": 4, "position": [0, 0.55], "shadow": {"opacity": 0.4, "offset": [0, 0.012], "blur": 0.03}}
{"id": "sticker", "asset": "badge", "start": 1.3, "duration": 3.7, "scale": 0.18, "position": [0.32, 0.42],
 "rotation": [{"t": 0, "v": -20, "ease": "out"}, {"t": 0.5, "v": -8}], "shadow": {}}
```

They go on two tracks, the sticker above. A caption gets the same lift from
`"shadow": {"blur": 0.005}` on its text clip. Turns are clockwise in
degrees; `check` judges turned text by the upright box around it.

## Webcam card from a stream recording

When the recording has the webcam inside the gameplay (a stream layout),
`crop` cuts each part out of the same file. Say the camera sits at
1826,246 (732×410) in a 2560×1440 recording: crop it to 4:3 around the face
and round its corners, over a white card one step larger:

```json
{"id": "ring", "shape": {"size": [0.5685, 0.2417], "color": "#ffffff", "radius": 0.0214}, "start": 0, "duration": 60, "position": [0, -0.6146]}
{"id": "cam", "asset": "stream", "start": 0, "duration": 60, "crop": [0.7234, 0.1806, 0.1891, 0.2528], "scale": 0.5556, "position": [0, -0.6146], "radius": 0.0319, "mute": true}
```

The gameplay below it is the same asset with `"crop"` on the game area and
`"fit": "cover"`, so the camera and any ads beside it are left out.

## Captions, TikTok style

One or two words at a time, white with a thick black contour, the key words
in yellow:

```json
{"id": "w12", "start": 8.53, "duration": 0.26, "position": [0, -0.36],
 "text": {"content": "tengo seguro", "size": 0.04, "font": "fonts/Montserrat-Black.ttf", "outline": 0.1, "color": "#ffd400"}}
```

A title with one part in another color uses `highlight`:

```json
"text": {"content": "JEFE, TENGO SEGURO", "highlight": "TENGO SEGURO", "size": 0.0625, "font": "fonts/Anton-Regular.ttf", "outline": 0.045, "line_height": 1}
```

## Picture in picture

The small picture goes on a higher track:

```json
{"id": "cam", "asset": "webcam", "start": 0, "duration": 30, "scale": 0.25, "position": [0.7, 0.7], "mute": true}
```

Set `mute` on whichever clip's sound you do not want.

## Dissolve between two clips

Put the second clip on a higher track, overlapping the end of the first, and
fade it in. On track `v1`:

```json
{"id": "a", "asset": "one", "start": 0, "duration": 5, "gain_db": [{"t": 4, "v": 0}, {"t": 5, "v": -60}]}
```

On track `v2`, above it:

```json
{"id": "b", "asset": "two", "start": 4, "duration": 5, "fade_in": 1}
```

The `gain_db` keys fade the first clip's sound out while the second's fades
in. Do not use `fade_out` on the lower clip: it would also darken its
picture and the dissolve would dip toward black.

## Slow motion, fast forward, freeze frame

Split where the speed should change, then set `speed` on the part:

```sh
dukcut edit project.json '[{"op":"split","clip":"c1","at":4},{"op":"set","clip":"c1_2","fields":{"speed":0.5}}]'
```

The slowed half now plays half as much source in the same time; trim or
extend its `duration` to taste (`describe --clip c1_2` shows the spare
source). A freeze frame of the moment at `in` is `"speed": 0`; it is
silent, so put music or the voice on another clip under it. Above speed `2`
kept-pitch sound gets choppy: set `"pitch": "shift"` or `"mute": true`.

## Music under speech

Music on an `audio` track, well below the voice, fading out at the end:

```json
{"id": "song", "asset": "music", "start": 0, "duration": 60, "gain_db": -18, "fade_in": 1, "fade_out": 3}
```

To lower it only while someone speaks, duck the music track under the
voice track:

```json
{"id": "music", "kind": "audio", "duck": {"under": ["voice"], "amount_db": -10}, "clips": [...]}
```

Then the music can sit at a comfortable level (`gain_db` around `-8`) and
drops by 10 dB whenever the voice has sound, going down just before it
starts. Raise `hold` if it comes back up between sentences, lower
`threshold_db` if a soft voice does not trigger it. On a project that
exists already:

```sh
dukcut edit project.json '{"op":"set_track","track":"music","fields":{"duck":{"under":["voice"]}}}'
```

For a dip at one moment that has nothing to do with speech, animate
`gain_db` instead:

```json
"gain_db": [{"t": 0, "v": -8}, {"t": 4.5, "v": -8}, {"t": 5, "v": -20}, {"t": 30, "v": -20}, {"t": 31, "v": -8}]
```

## Finishing the sound

Set a loudness target, which also turns the limiter on:

```sh
dukcut edit project.json '{"op":"set_output","fields":{"loudness":-14}}'
dukcut check project.json --no-pictures    # audio  -14.0 LUFS, peak -1.0 dBFS
```

The whole mix gets one gain to reach `-14` LUFS and peaks are held at
`-1` dBFS, so there is no need to lower clips by hand when `check` reports
`clipping`. Without a target, `{"limiter": {}}` alone only stops clipping.

## Vertical video from horizontal footage

```sh
dukcut edit project.json '{"op":"set_output","fields":{"width":1080,"height":1920}}'
```

Then give each footage clip `"fit": "cover"` to fill the frame (the sides are
cropped), and move the crop with `position` if the subject is off-center.
Check with `dukcut sheet`. Text and shapes are sized relative to the canvas
and will need their sizes and positions revisited.

## Title card

A full-canvas shape with text over it; no footage needed:

```json
{"id": "cards", "kind": "video", "clips": [
  {"id": "card", "shape": {"size": [1, 1], "color": "#101418"}, "start": 0, "duration": 2.5, "fade_out": 0.4}]},
{"id": "titles", "kind": "video", "clips": [
  {"id": "title", "text": {"content": "Chapter one", "size": 0.1}, "start": 0.3, "duration": 2.2, "fade_in": 0.4, "fade_out": 0.4}]}
```

## Many videos from one template

A template is a project file whose strings may hold `{{placeholders}}`:

```json
{
  "$vars": {"name": {"description": "Shown in the lower third"}, "role": {"default": "Guest"}, "hold": {"default": 3}},
  "version": 1,
  "output": {"width": 1280, "height": 720, "fps": 30},
  "assets": {"a": {"path": "a.mp4"}},
  "tracks": [
    {"id": "v", "kind": "video", "clips": [{"id": "main", "asset": "a", "start": 0, "duration": "{{hold}}"}]},
    {"id": "words", "kind": "video", "clips": [
      {"id": "name", "text": {"content": "{{name}}\n{{role}}"}, "start": 0.5, "duration": 2}]}
  ]
}
```

```sh
dukcut template card.json --list
dukcut template card.json --vars people.json -o '{{index}}-{{name}}.json'
for p in [0-9]*-*.json; do dukcut render "$p" -o "${p%.json}.mp4"; done
```

- `people.json` is a list of objects, one per video: `[{"name": "Ana", "role": "Host"}, {"name": "Luis"}]`.
- A string that is only a placeholder takes the value as it is, so
  `"{{hold}}"` becomes the number `3`. Inside longer text the value is
  written out. `{{person.name}}` and `{{rows.0}}` reach into objects and lists.
- `$vars` is optional. With it, an undeclared variable is an error and one
  without a `default` must be given.
- All projects are validated before any is written. Asset paths are relative
  to where each project is saved, so write them beside the template.

Templates only substitute. For a clip per row, or times computed from data,
build the project in code.

## Building a project in code

Any language can write the JSON. In TypeScript, the SDK in the dukcut
repository (`sdk/typescript`) has the types, a builder that lays clips end
to end, and a wrapper around the command:

```ts
import { Dukcut, project } from "dukcut";

const build = project({ width: 1280, height: 720, fps: 30 });
build.asset("a", "a.mp4");
const video = build.track("v");
const words = build.track("words");
for (const [index, line] of ["First", "Second", "Third"].entries()) {
  video.media("a", { in: index * 5, duration: 2 });        // follows the previous clip
  words.text(line, { start: index * 2 + 0.2, duration: 1.6, position: [0, 0.7] });
}
const path = await build.save("project.json");
const dukcut = new Dukcut();                                // $DUKCUT_BIN, or dukcut on the PATH
await dukcut.validate(path);                                // throws DukcutError with .issues
await dukcut.render(path, "out.mp4");
```
