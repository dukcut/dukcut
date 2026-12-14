# Media files

Where a project's files come from and how it finds them again: assets
downloaded from an address, and files that moved.

## Assets from an address

An asset can name where its file comes from instead of a path:

```json
"assets": {
  "broll": {"url": "https://cdn.example.com/stock/city-night.mp4"},
  "logo": {"url": "https://example.com/brand/logo.png", "sha256": "9f2c…"}
}
```

`dukcut fetch` downloads it:

```bash
dukcut fetch project.json
```

```
broll  downloaded  media/city-night-3fa1c2d9.mp4  18734512 bytes  sha256 41be…
logo  downloaded  media/logo-a07e55b1.png  20411 bytes  sha256 9f2c…
saved  project.json
```

Downloads run outside the project lock. Before publishing the files,
`fetch` rechecks each downloaded asset's URL, pinned hash, path and
fingerprint. If one changed, it discards the staged downloads and reports
`revision_conflict`. Unrelated edits are preserved.

Each file goes into `media/` beside the project file, or into
`.dukcut/downloads/` when there is no `media/` folder (`--into DIR` puts
it elsewhere). Its name is the last part of the address made safe
(letters, digits, `-`, `_` and `.`), a dash and eight hex digits of the
address, so two addresses never share a name, and the extension of the
address, or one from the server's `Content-Type` when the address has
none. `fetch` then writes the asset's `path` (and its `fingerprint`, see
below) into the project as an edit: `dukcut undo` takes it back. The
`url` stays, as where the file came from.

A render never downloads anything. Until an asset a clip plays is
fetched, the project does not validate, and `validate`, `check` and
`render` give one issue per asset (an asset no clip plays yet may wait, so
an edit can add it by `url` before `fetch` and its clips after):

```
error  asset_not_fetched  /assets/broll/url  asset broll has not been downloaded from https://cdn.example.com/stock/city-night.mp4
       fix: run `dukcut fetch project.json` to download every asset that has a url (or `--asset broll` for this one); a render never downloads
```

Once fetched, the project renders offline, and it can be copied to
another machine with its `media/` folder.

| Flag | What it does |
|---|---|
| `--asset ID` | Only this asset (may be repeated) |
| `--update` | Asks the server again for files already downloaded, with the `ETag` and `Last-Modified` it gave (kept in `.dukcut/fetched.json`), and downloads those it says changed |
| `--into DIR` | Where to put the files |
| `--max-size MB` | The largest file to download, 4096 by default |
| `--timeout SECONDS` | Gives up on a download that takes longer; none by default, but one that stalls for a minute is stopped, and connecting gives up after 30 seconds |
| `--allow-private` | Allows addresses on this machine or a private network (also `DUKCUT_FETCH_ALLOW_PRIVATE=1`) |
| `--dry-run` | Lists what would be downloaded |

`--json` answers `saved`, `folder`, `changes` and `assets`, each with
`id`, `url`, `status` (`downloaded`, `present`, `unchanged`, `updated`,
`would_download`), `path`, `bytes` and `sha256`.

### Checks

What is downloaded is checked before it is used: it must not be empty, it
must be as long as the server said, it must be a video, sound or image
dukcut can read (a web page in its place is refused with
`fetch_not_media`), and when the asset has a `sha256` it must match it
(`sha256_mismatch`). A file that fails is deleted; one already there is
kept. `fetch` prints the SHA-256 of what it got: copy it into the asset's
`sha256` to pin the file, so that a changed file at the same address is
refused rather than used.

### Safety

Project files and the addresses in them may come from someone else, so
`fetch` is careful with them:

- Only `https://` and `http://` are fetched; `file:`, `ftp:` and the rest
  are refused (`invalid_url`).
- An address on this machine or a private network (`localhost`, `127.x`,
  `10.x`, `172.16–31.x`, `192.168.x`, `169.254.x`, `100.64–127.x`, `::1`,
  `fc00::/7`, `fe80::/10`) is refused (`fetch_refused_private`) unless
  `--allow-private` is given. The host's addresses are looked up first,
  and the download is pinned to the address that was checked.
- dukcut follows redirects itself, at most 5, checking each address the
  same way; a redirect to anything but http(s), or from https down to http,
  is refused (`fetch_refused_redirect`).
- A file larger than `--max-size` is refused (`fetch_too_large`), and is
  written to a temporary file in the download folder, never held in
  memory, then renamed into place once it passed every check.
- The file name never holds a path separator, `..` or a leading dot, so
  an address cannot write outside the download folder.
- Credentials in an address (`user:password@`, and query values that look
  like tokens, keys or signatures) are used to download but never printed:
  messages and `--json` answers show `***`. The address reaches curl on its
  standard input, not its command line.
- What is downloaded is only read as media, never run.

Downloads use `curl`, which must be installed (it is on macOS and most
Linux systems; the install script needs it too). `~/.curlrc` is ignored.
What dukcut cannot check: a proxy set in the environment (`https_proxy`)
is used, and it then looks up the host itself, so the private-address
check is only as good as the proxy's own rules; and `--max-size` stops a
download whose size the server does not announce only with curl 8.4 or
later (an older curl downloads it whole before it is refused).

Fonts, LUTs and transcripts have no `url`: download them by hand and give
their path. `probe` and the other commands that take a file take a path
only.

## Files that moved

A project names its files by path, so moving a file, renaming it, or
opening the project on another machine breaks it:

```
error  asset_unreadable  /assets/interview/path  asset interview: no file at media/interview.mp4
       fix: if it moved or was renamed, `dukcut relink project.json` finds every missing file under the project's folder (add `--search DIR` to look elsewhere); paths are relative to the project file
```

`dukcut relink` finds them and writes where they are:

```bash
dukcut relink project.json --dry-run            # what it would do
dukcut relink project.json                      # do it
dukcut relink project.json --search /Volumes/Footage
```

It looks for every missing asset file and transcript, and every missing
entry of `fonts`, under the project's folder (or the `--search` folders),
up to `--depth` folders deep (8) and `--max-files` files (100 000),
leaving out hidden folders such as `.git` and `.dukcut`.

A file is only linked when it is known to be the same file. What makes it
known is the asset's `fingerprint`: its size, a hash of its first and
last megabyte (cheap even for a file of many gigabytes), its length and
its streams. `fetch` writes it, and so does:

```bash
dukcut relink project.json --remember
```

which records the fingerprint of every asset file that is there. Do it
once the media is in place; it is the only thing that writes it, and
`render` never changes the project.

| Found | What happens |
|---|---|
| A file with the asset's fingerprint, under any name | Linked (`by: fingerprint`): a renamed file is found too |
| One file of the same name, without a fingerprint to compare, or with another content | Listed as `name_only` with the file; linked only with `--accept-name` |
| Several files of the same name | Listed as `ambiguous` with them all |
| Nothing | `not_found` |

`--asset ID=PATH` links an asset to a file you name, whatever it holds.
Transcripts and fonts have no fingerprint, so they are linked by name with
`--accept-name`.

Paths are written relative to the project file when the file is in its
folder, absolute otherwise. `relink` also lists, as `outside`, the files
the project names by an absolute path outside its folder: another machine
will not have them there.

`--json` answers `saved`, `changes`, `searched`, `truncated`, `outside`
and `files`, each with `kind` (`asset`, `transcript`, `font`), `id`,
`pointer`, `was`, `status` (`linked`, `would_link`, `remembered`,
`name_only`, `ambiguous`, `not_found`), `by` (`fingerprint`, `name`,
`given`), `path` and `candidates`.

Image sequences, LUTs and the `font` of a text are not looked for: fix
their paths with an edit.

### Moving a project to another machine

1. On the first machine: `dukcut relink project.json --remember`.
2. Copy the project folder with its media (`rsync -a` or a copy that keeps
   modification times keeps the render cache valid; `.dukcut/` holds the
   cache and need not travel).
3. On the other machine: `dukcut relink project.json --search
   /where/the/media/is`, then `dukcut validate project.json`.

The render cache knows a fingerprinted file by its fingerprint, size and
modification time rather than by its path, so a file moved or renamed
(which keeps its modification time) is not encoded again: only the sound,
which is quick, is. A file without a fingerprint is known by its path, and
everything showing it is encoded again after a move. Recording
fingerprints draws each fingerprinted asset's pieces once more, the next
time it renders.
