---
name: dukcut
description: Edit, review and render video or audio with dukcut. Use for dukcut JSON projects, transcript cuts, captions, beat sync, overlays, color and export.
---

Read the project's AGENTS.md, STYLE.md and video NOTES.md when present.
Keep dialogue and captions in the video's language. Preserve the user's exact wording.
Use the installed binary as the reference. If missing, ask before switching tools.

## Inspect only what you need

Start with `dukcut context PROJECT --json`. Check `problems` even on success.
If `truncated` is true, verify exact IDs in the project and use
`dukcut describe PROJECT --clip ID` or `--range 10:20` for details.
Asset paths start at the project file. Check source times against timeline
times before cutting on transcript words.

If unsure what the installed build supports, check `dukcut capabilities --json` once.
Use `dukcut COMMAND --help` for flags. Request just the relevant schema.

```sh
dukcut schema --op trim --compact
dukcut schema --section text --compact
dukcut schema --command render --compact
```

## Edit and recover

Use `dukcut edit` for undoable changes. For example, to shorten the
placeholder in a fresh project by half a second, inspect the context, then
set `revision` to its exact revision and `key` to a unique ID for this edit.
Keep both with the request across retries.

```sh
p=videos/main/project.json
ops='[{"op":"trim","clip":"placeholder","tail":0.5}]'
printf '%s' "$ops" | dukcut edit "$p" - --json --if-revision "$revision" --dry-run
```

Review the changes before saving. For large batches, redirect a JSON array
from a file into the same command with `- < ops.json`.

```sh
printf '%s' "$ops" | dukcut edit "$p" - --json --if-revision "$revision" --idempotency-key "$key"
```

- Lost reply? Retry the same request with the original key. A `replayed`
  response confirms the earlier edit even when `issues` now reports missing media.
- On `revision_conflict`, read fresh context and reconsider the edit. On
  `idempotency_conflict`, check which request used that key before continuing.
- For invalid input, inspect each issue's `path` and `hint`, then dry-run the correction.
- Use `options` and `choose` for subjective alternatives. If `recorded` is
  false after a saved choice, fix the output problem and repeat the same
  `choose` with `--record-only` before another choice or regeneration.

Review the delivered cut yourself. Inspect text, crop and contrast with
`frame` or `sheet`. Watch transitions and listen across cuts with a range
render. Check every warning from `dukcut check` at its timestamp.
Report what you verified and which senses or ranges you could not check.
