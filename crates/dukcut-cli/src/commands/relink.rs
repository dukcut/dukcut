//! `relink`: finds the files a project uses that are no longer where it
//! says, and writes where they are now.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::Result;
use dukcut_core::Issue;
use dukcut_core::edit::Op;
use dukcut_core::project::Fingerprint;
use dukcut_core::sequence::is_sequence;
use serde_json::{Map, Value};

use crate::cli::RelinkArgs;
use crate::commands::edit::Editing;
use crate::commands::fetch::written_path;
use crate::common::{Hinted, Invalid};
use crate::output::{self, RelinkAnswer, RelinkedFile, Yes};

/// A file the project names that is not there.
struct Missing {
    kind: &'static str,
    id: String,
    pointer: String,
    was: String,
    fingerprint: Option<Fingerprint>,
}

/// A file seen while looking.
struct Seen {
    path: PathBuf,
    name: String,
    size: u64,
}

/// `dukcut relink`.
pub fn relink_command(args: &RelinkArgs, as_json: bool) -> Result<()> {
    let editing = Editing::open(&args.project, args.dry_run)?;
    let project = editing.project()?;
    let base = match args.project.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut given = BTreeMap::new();
    for entry in &args.assets {
        let issue = match entry.split_once('=') {
            Some((id, _)) if !project.assets.contains_key(id) => {
                Issue::new("unknown_asset", "", format!("no asset named {id:?}"))
                    .with_hint("--asset takes an asset's id and the file it is now, as in --asset intro=footage/intro.mp4")
            }
            Some((_, path)) if !Path::new(path).is_file() => {
                Issue::new("invalid_argument", "", format!("no file at {path}"))
                    .with_hint("give the file's path from where dukcut runs")
            }
            Some((id, path)) => {
                given.insert(id.to_string(), PathBuf::from(path));
                continue;
            }
            None => Issue::new("invalid_argument", "", format!("--asset {entry}: no ="))
                .with_hint("write it as ID=PATH"),
        };
        return Err(Invalid::from(issue).into());
    }

    let exists = |path: &str| base.join(path).exists();
    let mut missing = Vec::new();
    let mut outside = Vec::new();
    let home = base.canonicalize().unwrap_or_else(|_| base.clone());
    let mut note_outside = |path: &str| {
        let path = Path::new(path);
        if path.is_absolute() && !path.starts_with(&home) {
            outside.push(path.display().to_string());
        }
    };
    for (id, asset) in &project.assets {
        if !asset.path.is_empty() {
            note_outside(&asset.path);
        }
        let gone = !asset.path.is_empty() && !is_sequence(&asset.path) && !exists(&asset.path);
        if gone || given.contains_key(id) {
            missing.push(Missing {
                kind: "asset",
                id: id.clone(),
                pointer: format!("/assets/{id}/path"),
                was: asset.path.clone(),
                fingerprint: asset.fingerprint.clone(),
            });
        }
        if let Some(transcript) = &asset.transcript {
            note_outside(transcript);
            if !transcript.is_empty() && !exists(transcript) {
                missing.push(Missing {
                    kind: "transcript",
                    id: id.clone(),
                    pointer: format!("/assets/{id}/transcript"),
                    was: transcript.clone(),
                    fingerprint: None,
                });
            }
        }
    }
    for (index, font) in project.fonts.iter().enumerate() {
        note_outside(font);
        if !exists(font) {
            missing.push(Missing {
                kind: "font",
                id: index.to_string(),
                pointer: format!("/fonts/{index}"),
                was: font.clone(),
                fingerprint: None,
            });
        }
    }

    let roots = match args.search.is_empty() {
        true => vec![base.clone()],
        false => args.search.clone(),
    };
    let looking = missing
        .iter()
        .any(|file| !given.contains_key(&file.id) || file.kind != "asset");
    let (seen, truncated) = match looking {
        true => walk(&roots, args.depth, args.max_files),
        false => (Vec::new(), false),
    };
    let mut ends: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut ends_of = |path: &Path| {
        ends.entry(path.to_path_buf())
            .or_insert_with(|| {
                dukcut_engine::fingerprint::ends(path)
                    .ok()
                    .map(|(_, ends)| ends)
            })
            .clone()
    };

    let mut files = Vec::new();
    // What each asset is to be set to, and the fonts list.
    let mut set: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    let mut fonts = project.fonts.clone();
    for file in &missing {
        let name = Path::new(&file.was)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut answer = RelinkedFile {
            kind: file.kind.into(),
            id: file.id.clone(),
            pointer: file.pointer.clone(),
            was: file.was.clone(),
            status: "not_found".into(),
            by: None,
            path: None,
            candidates: Vec::new(),
        };
        let mut found: Option<(PathBuf, &str)> = None;
        if file.kind == "asset"
            && let Some(path) = given.get(&file.id)
        {
            found = Some((path.clone(), "given"));
        }
        if found.is_none()
            && let Some(print) = &file.fingerprint
        {
            let mut matches: Vec<&Seen> = seen
                .iter()
                .filter(|candidate| candidate.size == print.size)
                .filter(|candidate| ends_of(&candidate.path).as_deref() == Some(&print.ends))
                .collect();
            // The same name first, when copies were made.
            matches.sort_by_key(|candidate| (candidate.name != name, candidate.path.clone()));
            found = matches
                .first()
                .map(|candidate| (candidate.path.clone(), "fingerprint"));
        }
        if found.is_none() {
            let named: Vec<&Seen> = seen
                .iter()
                .filter(|candidate| candidate.name == name)
                .collect();
            answer.candidates = named
                .iter()
                .map(|candidate| written_path(&candidate.path, &base))
                .collect();
            match named.len() {
                0 => {}
                1 if args.accept_name => found = Some((named[0].path.clone(), "name")),
                1 => answer.status = "name_only".into(),
                _ => answer.status = "ambiguous".into(),
            }
        }
        if let Some((path, by)) = found {
            let written = written_path(&path, &base);
            answer.status = if args.dry_run { "would_link" } else { "linked" }.into();
            answer.by = Some(by.into());
            answer.path = Some(written.clone());
            answer.candidates.clear();
            match file.kind {
                "asset" => {
                    let fields = set.entry(file.id.clone()).or_default();
                    fields.insert("path".into(), Value::String(written));
                    // Another file than the one remembered: remember it.
                    if by != "fingerprint" && (file.fingerprint.is_some() || args.remember) {
                        let print = dukcut_engine::fingerprint::of(&path)?;
                        fields.insert("fingerprint".into(), serde_json::to_value(print)?);
                    }
                }
                "transcript" => {
                    set.entry(file.id.clone())
                        .or_default()
                        .insert("transcript".into(), Value::String(written));
                }
                _ => {
                    if let Ok(index) = file.id.parse::<usize>() {
                        fonts[index] = written;
                    }
                }
            }
        }
        files.push(answer);
    }

    if args.remember {
        for (id, asset) in &project.assets {
            if set
                .get(id)
                .is_some_and(|fields| fields.contains_key("path"))
                || asset.path.is_empty()
                || is_sequence(&asset.path)
                || !exists(&asset.path)
            {
                continue;
            }
            let print = dukcut_engine::fingerprint::of(&base.join(&asset.path))?;
            if asset.fingerprint.as_ref() == Some(&print) {
                continue;
            }
            set.entry(id.clone())
                .or_default()
                .insert("fingerprint".into(), serde_json::to_value(print)?);
            files.push(RelinkedFile {
                kind: "asset".into(),
                id: id.clone(),
                pointer: format!("/assets/{id}/fingerprint"),
                was: asset.path.clone(),
                status: "remembered".into(),
                by: None,
                path: None,
                candidates: Vec::new(),
            });
        }
    }

    let mut ops: Vec<Op> = set
        .into_iter()
        .map(|(id, fields)| Op::SetAsset { id, fields })
        .collect();
    if fonts != project.fonts {
        let mut fields = Map::new();
        fields.insert("fonts".into(), serde_json::to_value(&fonts)?);
        ops.push(Op::SetProject { fields });
    }
    let changes = editing.save_ops(&ops)?;
    let saved = !args.dry_run && !changes.is_empty();
    outside.sort();
    outside.dedup();
    if as_json {
        output::print(&RelinkAnswer {
            ok: Yes,
            saved,
            files,
            outside,
            searched: seen.len(),
            truncated,
            changes,
        });
        return Ok(());
    }
    if files.is_empty() {
        println!("every file is where the project says");
    }
    for file in &files {
        let what = format!("{} {}", file.kind, file.id);
        match (&file.path, file.status.as_str()) {
            (Some(path), _) => println!(
                "{what}  {}  {} -> {path}  (by {})",
                file.status,
                file.was,
                file.by.as_deref().unwrap_or("-")
            ),
            (None, "name_only") => println!(
                "{what}  same name, content unknown or different: {}  (link it with --accept-name or --asset {}={})",
                file.candidates.join(", "),
                file.id,
                file.candidates.first().map_or("", String::as_str)
            ),
            (None, "ambiguous") => println!(
                "{what}  several files named so: {}  (pick one with --asset ID=PATH)",
                file.candidates.join(", ")
            ),
            (None, status) => println!("{what}  {status}  {}", file.was),
        }
    }
    for path in &outside {
        println!(
            "note  {path} is outside the project's folder: another machine will not have it there"
        );
    }
    if truncated {
        println!(
            "note  stopped after {} files or {} folders deep: pass --search with a narrower folder, or raise --max-files / --depth",
            seen.len(),
            args.depth
        );
    }
    if saved {
        println!("saved  {}", args.project.display());
    }
    Ok(())
}

/// The files under `roots`, at most `depth` folders deep and `limit` in
/// all, leaving out hidden files and folders (`.git`, `.dukcut`) and not
/// following links to folders; and whether it stopped short.
fn walk(roots: &[PathBuf], depth: usize, limit: usize) -> (Vec<Seen>, bool) {
    let mut seen = Vec::new();
    let mut truncated = false;
    let mut queue: VecDeque<(PathBuf, usize)> =
        roots.iter().map(|root| (root.clone(), 0)).collect();
    while let Some((dir, level)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                match level < depth {
                    true => queue.push_back((entry.path(), level + 1)),
                    false => truncated = true,
                }
                continue;
            }
            let Ok(metadata) = std::fs::metadata(entry.path()) else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            if seen.len() >= limit {
                return (seen, true);
            }
            seen.push(Seen {
                path: entry.path(),
                name,
                size: metadata.len(),
            });
        }
    }
    (seen, truncated)
}
