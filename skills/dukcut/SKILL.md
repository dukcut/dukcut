---
name: dukcut
description: Edit, review and render video or audio with dukcut. Use for dukcut JSON projects, transcript cuts, captions, beat sync, overlays, color and export.
---

Read the project's AGENTS.md, STYLE.md and video NOTES.md when present.
Keep dialogue and captions in the video's language. Preserve the user's exact wording.
Use the installed binary as the reference. If missing, ask before switching tools.

```sh
dukcut --version
dukcut --help
dukcut schema
dukcut schema --ops
dukcut schema --transcript
dukcut schema --answers
```

Use `dukcut edit` for undoable changes. Asset paths start at the project file.
Read `dukcut describe PROJECT --json` before editing a shared project. Pass
its `revision` to `edit --if-revision` and choose a unique `--idempotency-key`
for each intended edit. If the response is lost, retry the same request
with the same key. A `replayed` response means it already ran. On
`revision_conflict`, read the latest project and reconsider the edit.
Check source times against timeline times before cutting on transcript words.
Use `dukcut options` and `dukcut choose` for subjective alternatives.

Review the delivered cut yourself. Inspect text, crop and contrast with
`frame` or `sheet`. Watch transitions and listen across cuts with a range
render. Check every warning from `dukcut check` at its timestamp.
Report what you verified and which senses or ranges you could not check.
