//! `dukcut templates`: discover, inspect, combine and apply project templates
//! and composable building blocks from a template registry (`dukcut/templates`
//! by default, another GitHub repo `owner/repo`, an HTTPS URL, or a local
//! directory).

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use dukcut_core::sha256::Sha256;
use dukcut_core::templates::{
    InsertAt, MergeOptions, MergePart, SearchQuery, TemplateBundle, TemplateEntry, TemplateIndex,
    TemplateKind, TemplateProvides, TemplateVar, merge_into, search,
};
use dukcut_core::{Issue, Project, Timeline, diff, marker, remote, template};
use dukcut_engine::history;
use serde_json::{Map, Value, json};

use crate::cli::{
    MergePartArg, TemplateKindArg, TemplatesAddArgs, TemplatesCommand, TemplatesFindArgs,
    TemplatesShowArgs, TemplatesUseArgs,
};
use crate::common::{Invalid, argument_issue, summary};
use crate::output::{
    self, MadeProject, Summary, TemplateAdded, TemplateDetail, TemplateMatch, TemplateShown,
    TemplatesFound, TemplatesUsed, Yes,
};

/// The default template registry when neither `--registry` nor
/// `$DUKCUT_TEMPLATES` is set.
pub const DEFAULT_REGISTRY: &str = "dukcut/templates";

/// How long a cached `index.json` stays fresh before re-fetching.
const INDEX_TTL: Duration = Duration::from_secs(15 * 60);

/// Maximum size of a fetched index or template file (8 MiB).
const MAX_FETCH_BYTES: u64 = 8 * 1024 * 1024;

/// Entry point for `dukcut templates <subcommand>`.
pub fn templates_command(command: &TemplatesCommand, as_json: bool) -> Result<()> {
    match command {
        TemplatesCommand::Find(args) => find_command(args, as_json),
        TemplatesCommand::Show(args) => show_command(args, as_json),
        TemplatesCommand::Use(args) => use_command(args, as_json),
        TemplatesCommand::Add(args) => add_command(args, as_json),
    }
}

// ---- Registry & Cache ----

#[derive(Clone, Debug)]
enum Registry {
    Local { label: String, dir: PathBuf },
    Remote { label: String, base_url: String },
}

impl Registry {
    fn resolve(explicit: Option<&str>) -> Result<Self> {
        let env_spec = std::env::var("DUKCUT_TEMPLATES")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let spec = explicit
            .or(env_spec.as_deref())
            .unwrap_or(DEFAULT_REGISTRY)
            .trim();
        Self::parse(spec)
    }

    fn parse(spec: &str) -> Result<Self> {
        if let Some(rest) = spec.strip_prefix("file://") {
            let dir = PathBuf::from(rest);
            return Ok(Registry::Local {
                label: dir.display().to_string(),
                dir,
            });
        }
        if spec.starts_with("https://") || spec.starts_with("http://") {
            if let Some(why) = remote::refused(spec) {
                bail!("invalid template registry {spec:?}: {why}");
            }
            let base = spec
                .trim_end_matches('/')
                .trim_end_matches("/index.json")
                .to_string();
            return Ok(Registry::Remote {
                label: base.clone(),
                base_url: base,
            });
        }
        let path = Path::new(spec);
        if spec.starts_with('/')
            || spec.starts_with("./")
            || spec.starts_with("../")
            || path.is_dir()
        {
            return Ok(Registry::Local {
                label: path.display().to_string(),
                dir: path.to_path_buf(),
            });
        }
        // GitHub shorthand: `owner/repo` or `owner/repo@ref`.
        let (repo_part, git_ref) = match spec.split_once('@') {
            Some((repo, git_ref)) if !git_ref.is_empty() => (repo, git_ref),
            _ => (spec, "main"),
        };
        let Some((owner, repo)) = repo_part.split_once('/') else {
            bail!(
                "invalid template registry {spec:?}: expected owner/repo, owner/repo@ref, an https:// URL, or a local directory"
            );
        };
        if !safe_segment(owner) || !safe_segment(repo) || !safe_ref(git_ref) {
            bail!("invalid template registry {spec:?}: unsafe characters in owner, repo or ref");
        }
        Ok(Registry::Remote {
            label: spec.to_string(),
            base_url: format!("https://raw.githubusercontent.com/{owner}/{repo}/{git_ref}"),
        })
    }

    fn label(&self) -> &str {
        match self {
            Registry::Local { label, .. } | Registry::Remote { label, .. } => label,
        }
    }

    fn load_index(&self, refresh: bool) -> Result<TemplateIndex> {
        match self {
            Registry::Local { dir, .. } => {
                let path = dir.join("index.json");
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("cannot read template index at {}", path.display()))?;
                serde_json::from_str(&text)
                    .with_context(|| format!("{} is not a valid template index", path.display()))
            }
            Registry::Remote { base_url, .. } => {
                let cache_dir = self.cache_dir()?;
                let index_path = cache_dir.join("index.json");
                let stamp_path = cache_dir.join(".fetched");
                let fresh = !refresh
                    && index_path.is_file()
                    && read_timestamp(&stamp_path).is_some_and(|at| {
                        SystemTime::now()
                            .duration_since(at)
                            .is_ok_and(|age| age < INDEX_TTL)
                    });
                if fresh
                    && let Ok(text) = std::fs::read_to_string(&index_path)
                    && let Ok(index) = serde_json::from_str::<TemplateIndex>(&text)
                {
                    return Ok(index);
                }

                let url = format!("{base_url}/index.json");
                match fetch_bytes(&url) {
                    Ok(bytes) => {
                        let text = String::from_utf8(bytes)
                            .context("template index is not valid UTF-8")?;
                        let index: TemplateIndex = serde_json::from_str(&text)
                            .context("remote index.json is not a valid template index")?;
                        let _ = std::fs::create_dir_all(&cache_dir);
                        let _ = std::fs::write(&index_path, &text);
                        let _ = write_timestamp(&stamp_path);
                        Ok(index)
                    }
                    Err(error) => {
                        // Offline resilience: fall back to a stale cached index if present.
                        if let Ok(text) = std::fs::read_to_string(&index_path)
                            && let Ok(index) = serde_json::from_str::<TemplateIndex>(&text)
                        {
                            return Ok(index);
                        }
                        Err(error).with_context(|| {
                            format!(
                                "cannot load template index from {} (pass --registry or set DUKCUT_TEMPLATES to use another source)",
                                self.label()
                            )
                        })
                    }
                }
            }
        }
    }

    fn load_file(
        &self,
        rel_path: &str,
        expected_sha256: Option<&str>,
        refresh: bool,
    ) -> Result<String> {
        validate_relative_path(rel_path)?;
        match self {
            Registry::Local { dir, .. } => {
                let full = dir.join(rel_path);
                let bytes = std::fs::read(&full)
                    .with_context(|| format!("cannot read template file {}", full.display()))?;
                verify_sha256(&bytes, expected_sha256, rel_path)?;
                String::from_utf8(bytes)
                    .with_context(|| format!("{} is not valid UTF-8", full.display()))
            }
            Registry::Remote { base_url, .. } => {
                let cache_path = self.cache_dir()?.join("files").join(rel_path);
                if !refresh
                    && cache_path.is_file()
                    && let Ok(bytes) = std::fs::read(&cache_path)
                {
                    let matches = expected_sha256.is_none_or(|want| sha256_hex(&bytes) == want);
                    if matches && let Ok(text) = String::from_utf8(bytes) {
                        return Ok(text);
                    }
                }
                let url = format!("{base_url}/{rel_path}");
                let bytes = fetch_bytes(&url).with_context(|| {
                    format!(
                        "cannot fetch template file {rel_path} from {}",
                        self.label()
                    )
                })?;
                verify_sha256(&bytes, expected_sha256, rel_path)?;
                let text = String::from_utf8(bytes)
                    .with_context(|| format!("{rel_path} is not valid UTF-8"))?;
                if let Some(parent) = cache_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&cache_path, &text);
                Ok(text)
            }
        }
    }

    fn cache_dir(&self) -> Result<PathBuf> {
        let root = std::env::var_os("XDG_CACHE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|home| PathBuf::from(home).join(".cache"))
            })
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .filter(|v| !v.is_empty())
                    .map(|home| PathBuf::from(home).join(".cache"))
            })
            .unwrap_or_else(std::env::temp_dir);
        let slug = sha256_hex(self.label().as_bytes());
        Ok(root.join("dukcut").join("templates").join(&slug[..16]))
    }
}

/// A resolved template specification: either a registry entry or a direct local JSON file.
enum LoadedTemplate {
    FromRegistry {
        id: String,
        registry: String,
        entry: Box<TemplateEntry>,
        raw: Value,
        readme: Option<String>,
    },
    LocalFile {
        id: String,
        path: PathBuf,
        raw: Value,
    },
}

impl LoadedTemplate {
    fn id(&self) -> &str {
        match self {
            LoadedTemplate::FromRegistry { id, .. } | LoadedTemplate::LocalFile { id, .. } => id,
        }
    }

    fn raw(&self) -> &Value {
        match self {
            LoadedTemplate::FromRegistry { raw, .. } | LoadedTemplate::LocalFile { raw, .. } => raw,
        }
    }

    fn registry_label(&self) -> String {
        match self {
            LoadedTemplate::FromRegistry { registry, .. } => registry.clone(),
            LoadedTemplate::LocalFile { path, .. } => path.display().to_string(),
        }
    }
}

/// Resolves a template reference such as `lower-third-clean`,
/// `owner/repo:lower-third-clean`, `owner/repo@ref:id`, or `./local.json`.
fn load_template(
    spec: &str,
    default_registry: &Registry,
    refresh: bool,
    with_readme: bool,
) -> Result<LoadedTemplate> {
    let as_path = Path::new(spec);
    if spec.ends_with(".json") && as_path.is_file() {
        let text = std::fs::read_to_string(as_path)
            .with_context(|| format!("cannot read {}", as_path.display()))?;
        let raw: Value = serde_json::from_str(&text)
            .with_context(|| format!("{} is not valid JSON", as_path.display()))?;
        let id = as_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(spec)
            .to_string();
        return Ok(LoadedTemplate::LocalFile {
            id,
            path: as_path.to_path_buf(),
            raw,
        });
    }

    let (registry, id) = split_template_spec(spec, default_registry)?;
    let index = registry.load_index(refresh)?;
    let entry = index
        .templates
        .iter()
        .find(|entry| entry.id == id)
        .cloned()
        .ok_or_else(|| {
            let suggestions = search(
                &index,
                &SearchQuery {
                    text: &id,
                    limit: 3,
                    ..Default::default()
                },
            );
            let mut issue = Issue::new(
                "unknown_template",
                "",
                format!("no template named {id:?} in {}", registry.label()),
            );
            issue.hint = if suggestions.is_empty() {
                Some("run `dukcut templates find` to list available templates".into())
            } else {
                let names: Vec<&str> = suggestions.iter().map(|h| h.entry.id.as_str()).collect();
                Some(format!("closest matches: {}", names.join(", ")))
            };
            Invalid::from(issue)
        })?;

    let text = registry.load_file(&entry.path, entry.sha256.as_deref(), refresh)?;
    let raw: Value = serde_json::from_str(&text)
        .with_context(|| format!("template {id} ({}) is not valid JSON", entry.path))?;
    let readme = if with_readme {
        entry
            .readme
            .as_deref()
            .and_then(|path| registry.load_file(path, None, refresh).ok())
    } else {
        None
    };

    Ok(LoadedTemplate::FromRegistry {
        id: entry.id.clone(),
        registry: registry.label().to_string(),
        entry: Box::new(entry),
        raw,
        readme,
    })
}

fn split_template_spec(spec: &str, default_registry: &Registry) -> Result<(Registry, String)> {
    // Support `owner/repo:id` and `owner/repo@ref:id`.
    if !spec.starts_with("http://")
        && !spec.starts_with("https://")
        && !spec.starts_with("file://")
        && let Some((reg_part, id_part)) = spec.rsplit_once(':')
        && reg_part.contains('/')
        && !id_part.is_empty()
    {
        return Ok((Registry::parse(reg_part)?, id_part.to_string()));
    }
    Ok((default_registry.clone(), spec.to_string()))
}

// ---- Subcommands ----

fn find_command(args: &TemplatesFindArgs, as_json: bool) -> Result<()> {
    let registry = Registry::resolve(args.registry.as_deref())?;
    let index = registry.load_index(args.refresh)?;
    let query_text = args.query.join(" ");
    let kind = args.kind.map(TemplateKindArg::into_kind);
    let hits = search(
        &index,
        &SearchQuery {
            text: &query_text,
            kind,
            tags: &args.tags,
            aspect: args.aspect.as_deref(),
            limit: args.limit,
        },
    );

    if as_json {
        let templates = hits
            .iter()
            .map(|hit| TemplateMatch::from_entry(hit.entry, hit.score))
            .collect();
        output::print(&TemplatesFound {
            ok: Yes,
            registry: registry.label().to_string(),
            query: (!query_text.is_empty()).then_some(query_text),
            total: index.templates.len(),
            templates,
        });
        return Ok(());
    }

    if hits.is_empty() {
        println!(
            "no templates matched in {} ({} available; run `dukcut templates find` to list all)",
            registry.label(),
            index.templates.len()
        );
        return Ok(());
    }

    for hit in &hits {
        let e = hit.entry;
        let aspects = if e.aspect.is_empty() {
            String::new()
        } else {
            format!(" [{}]", e.aspect.join(","))
        };
        println!(
            "{:<26} {:<8} {}{}",
            e.id,
            e.kind.as_str(),
            e.summary,
            aspects
        );
        if !e.tags.is_empty() {
            println!("{:<26} tags: {}", "", e.tags.join(", "));
        }
    }
    println!(
        "\n{} template(s) shown from {}  (inspect with `dukcut templates show <id>`)",
        hits.len(),
        registry.label()
    );
    Ok(())
}

fn show_command(args: &TemplatesShowArgs, as_json: bool) -> Result<()> {
    let registry = Registry::resolve(args.registry.as_deref())?;
    let loaded = load_template(&args.template, &registry, args.refresh, true)?;

    let declared_vars = template::variables(loaded.raw())
        .map_err(|problem| Invalid::from(Issue::new("invalid_template", "", problem)))?;
    let vars: Vec<TemplateVar> = declared_vars
        .into_iter()
        .map(|v| TemplateVar {
            name: v.name,
            description: v.description,
            required: v.default.is_none(),
            default: v.default,
        })
        .collect();

    let (detail, reg_label) = match &loaded {
        LoadedTemplate::FromRegistry {
            registry,
            entry,
            readme,
            ..
        } => (
            TemplateDetail {
                id: entry.id.clone(),
                name: entry.name.clone(),
                kind: entry.kind,
                summary: entry.summary.clone(),
                description: entry.description.clone(),
                tags: entry.tags.clone(),
                aspect: entry.aspect.clone(),
                duration: entry.duration,
                provides: entry.provides.clone(),
                pairs_with: entry.pairs_with.clone(),
                variables: vars,
                author: entry.author.clone(),
                path: entry.path.clone(),
                readme: readme.clone(),
            },
            registry.clone(),
        ),
        LoadedTemplate::LocalFile { id, path, raw } => {
            let provides = inspect_provides(raw);
            let kind = if raw.get("output").is_some() {
                TemplateKind::Project
            } else {
                TemplateKind::Block
            };
            (
                TemplateDetail {
                    id: id.clone(),
                    name: id.clone(),
                    kind,
                    summary: "Local template file".into(),
                    description: None,
                    tags: vec![],
                    aspect: vec![],
                    duration: None,
                    provides,
                    pairs_with: vec![],
                    variables: vars,
                    author: None,
                    path: path.display().to_string(),
                    readme: None,
                },
                path.display().to_string(),
            )
        }
    };

    if as_json {
        output::print(&TemplateShown {
            ok: Yes,
            registry: reg_label,
            template: detail,
            raw: args.raw.then(|| loaded.raw().clone()),
        });
        return Ok(());
    }

    println!(
        "{}  ({})  [{}]",
        detail.name,
        detail.id,
        detail.kind.as_str()
    );
    println!("{}", detail.summary);
    if let Some(desc) = &detail.description {
        println!("\n{desc}");
    }
    if !detail.aspect.is_empty() {
        println!("\naspect:      {}", detail.aspect.join(", "));
    }
    if let Some(duration) = detail.duration {
        println!("duration:    {duration:.2}s");
    }
    if !detail.tags.is_empty() {
        println!("tags:        {}", detail.tags.join(", "));
    }
    if !detail.provides.is_empty() {
        let mut parts = Vec::new();
        if !detail.provides.compositions.is_empty() {
            parts.push(format!(
                "compositions: {}",
                detail.provides.compositions.join(", ")
            ));
        }
        if !detail.provides.styles.is_empty() {
            parts.push(format!("styles: {}", detail.provides.styles.join(", ")));
        }
        if !detail.provides.tracks.is_empty() {
            parts.push(format!("tracks: {}", detail.provides.tracks.join(", ")));
        }
        if !detail.provides.variants.is_empty() {
            parts.push(format!("variants: {}", detail.provides.variants.join(", ")));
        }
        println!("provides:    {}", parts.join(" | "));
    }
    if !detail.pairs_with.is_empty() {
        println!("pairs with:  {}", detail.pairs_with.join(", "));
    }
    if !detail.variables.is_empty() {
        println!("\nvariables:");
        for v in &detail.variables {
            let default = match &v.default {
                Some(d) => format!("default {d}"),
                None => "required".into(),
            };
            let desc = v.description.as_deref().unwrap_or("");
            println!("  {:<18} {:<20} {}", v.name, default, desc);
        }
    }
    if let Some(readme) = &detail.readme {
        println!("\n{}", readme.trim());
    }
    if args.raw {
        println!("\n{}", serde_json::to_string_pretty(loaded.raw())?);
    }
    Ok(())
}

fn use_command(args: &TemplatesUseArgs, as_json: bool) -> Result<()> {
    let registry = Registry::resolve(args.registry.as_deref())?;
    let base = load_template(&args.template, &registry, args.refresh, false)?;
    let mut with_blocks = Vec::new();
    for spec in &args.with {
        with_blocks.push(load_template(spec, &registry, args.refresh, false)?);
    }
    let mut appended = Vec::new();
    for spec in &args.append {
        appended.push(load_template(spec, &registry, args.refresh, false)?);
    }

    let sets = parse_var_sets(args.vars.as_deref(), &args.set)?;
    anyhow::ensure!(
        sets.len() == 1 || args.output.is_some(),
        "making several projects needs --output with a placeholder, e.g. -o 'out-{{{{index}}}}.json'"
    );

    let mut all_loaded: Vec<&LoadedTemplate> = Vec::new();
    all_loaded.push(&base);
    all_loaded.extend(with_blocks.iter());
    all_loaded.extend(appended.iter());

    let used_names: Vec<String> = all_loaded.iter().map(|t| t.id().to_string()).collect();

    // Validate variable names against the union of declared $vars across all combined templates.
    let mut declared_union: BTreeSet<String> = BTreeSet::new();
    let mut any_strict = false;
    for loaded in &all_loaded {
        if loaded.raw().get("$vars").is_some() {
            any_strict = true;
            let vars = template::variables(loaded.raw())
                .map_err(|p| Invalid::from(Issue::new("invalid_template", "", p)))?;
            for v in vars {
                declared_union.insert(v.name);
            }
        }
    }

    let mut made: Vec<(Option<PathBuf>, String, Timeline)> = Vec::new();
    for (index, values) in sets.iter().enumerate() {
        let which = match sets.len() {
            1 => String::new(),
            _ => format!("set {}: ", index + 1),
        };
        if any_strict {
            let unknown: Vec<Issue> = values
                .keys()
                .filter(|k| !declared_union.contains(*k))
                .map(|k| {
                    let known: Vec<&str> = declared_union.iter().map(String::as_str).collect();
                    Issue::new(
                        "template_failed",
                        "",
                        format!(
                            "{which}unknown variable {k:?}; combined templates declare: {}",
                            known.join(", ")
                        ),
                    )
                })
                .collect();
            if !unknown.is_empty() {
                return Err(Invalid(unknown).into());
            }
        }

        let base_bundle = expand_bundle(&base, values, &which)?;
        let mut project = base_bundle.into_project();

        for block in &with_blocks {
            let bundle = expand_bundle(block, values, &which)?;
            merge_into(&mut project, &bundle, &MergeOptions::default());
        }
        for tail in &appended {
            let bundle = expand_bundle(tail, values, &which)?;
            merge_into(
                &mut project,
                &bundle,
                &MergeOptions {
                    at: InsertAt::End,
                    ..Default::default()
                },
            );
        }

        let target = match &args.output {
            Some(pattern) => {
                let mut scope = values.clone();
                scope.insert("index".into(), json!(index + 1));
                let expanded = template::expand_text(pattern, &scope).map_err(|problems| {
                    Invalid(
                        problems
                            .into_iter()
                            .map(|p| {
                                Issue::new("template_failed", "", format!("{which}--output{p}"))
                            })
                            .collect(),
                    )
                })?;
                Some(PathBuf::from(expanded))
            }
            None => None,
        };
        if let Some(repeated) = target
            .as_ref()
            .filter(|t| made.iter().any(|(m, ..)| m.as_ref() == Some(*t)))
        {
            bail!(
                "two sets of values would be saved to {}; put a placeholder such as {{{{index}}}} in --output",
                repeated.display()
            );
        }

        let fallback_home = PathBuf::from("project.json");
        let home = target.as_deref().unwrap_or(&fallback_home);
        let timeline = dukcut_engine::resolve(&project, home).map_err(|mut issues| {
            issues
                .iter_mut()
                .for_each(|issue| issue.message = format!("{which}{}", issue.message));
            Invalid(issues)
        })?;
        made.push((target, project.to_json(), timeline));
    }

    let mut projects = Vec::new();
    for (target, text, timeline) in &made {
        match target {
            Some(target) => {
                if let Some(parent) = target.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent)
                        .with_context(|| format!("cannot create {}", parent.display()))?;
                }
                std::fs::write(target, text)
                    .with_context(|| format!("cannot write {}", target.display()))?;
                if !as_json {
                    println!("ok  {}  {}", target.display(), summary(timeline));
                }
                projects.push(MadeProject {
                    path: Some(target.clone()),
                    project: None,
                    summary: Summary::of(timeline),
                });
            }
            None if as_json => projects.push(MadeProject {
                path: None,
                project: Some(serde_json::from_str(text)?),
                summary: Summary::of(timeline),
            }),
            None => println!("{text}"),
        }
    }

    if as_json {
        output::print(&TemplatesUsed {
            ok: Yes,
            registry: base.registry_label(),
            templates: used_names,
            projects,
        });
    }
    Ok(())
}

fn add_command(args: &TemplatesAddArgs, as_json: bool) -> Result<()> {
    let registry = Registry::resolve(args.registry.as_deref())?;
    let loaded = load_template(&args.template, &registry, args.refresh, false)?;

    let before_text = std::fs::read_to_string(&args.project)
        .with_context(|| format!("cannot read {}", args.project.display()))?;
    let before = Project::read_json(&before_text).map_err(Invalid::from)?;

    let sets = parse_var_sets(args.vars.as_deref(), &args.set)?;
    anyhow::ensure!(
        sets.len() == 1,
        "`dukcut templates add` takes a single object in --vars, not a list"
    );
    let values = &sets[0];
    let bundle = expand_bundle(&loaded, values, "")?;

    let at = match args.at.as_deref() {
        None => InsertAt::Time(0.0),
        Some(text) if text.eq_ignore_ascii_case("end") => InsertAt::End,
        Some(text) => {
            if let Ok(seconds) = text.parse::<f64>() {
                anyhow::ensure!(
                    seconds.is_finite() && seconds >= 0.0,
                    "--at must be a non-negative time in seconds, a marker (@id), or \"end\""
                );
                InsertAt::Time(seconds)
            } else {
                let timeline = dukcut_engine::resolve(&before, &args.project).map_err(Invalid)?;
                let seconds = marker::seconds(text, &timeline.markers)
                    .map_err(|error| Invalid::from(argument_issue("--at", text, error)))?;
                InsertAt::Time(seconds)
            }
        }
    };

    let options = MergeOptions {
        at,
        ripple: args.ripple,
        prefix: args.prefix.clone(),
        replace: args.replace,
        only: args
            .only
            .iter()
            .copied()
            .map(MergePartArg::into_part)
            .collect(),
    };

    let mut after = before.clone();
    let report = merge_into(&mut after, &bundle, &options);
    let timeline = dukcut_engine::resolve(&after, &args.project).map_err(Invalid)?;
    let changes = diff::diff(&before, &after);
    let saved = !args.dry_run && !changes.is_empty();

    if saved {
        let after_text = after.to_json();
        std::fs::write(&args.project, &after_text)
            .with_context(|| format!("cannot write {}", args.project.display()))?;
        history::record(&args.project, &before_text, &after_text)
            .context("cannot record undo history")?;
    }

    if as_json {
        output::print(&TemplateAdded {
            ok: Yes,
            registry: loaded.registry_label(),
            template: loaded.id().to_string(),
            saved,
            added: report,
            changes,
            summary: Summary::of(&timeline),
        });
        return Ok(());
    }

    changes.iter().take(20).for_each(|line| println!("{line}"));
    if changes.len() > 20 {
        println!("... and {} more changes", changes.len() - 20);
    }
    if changes.is_empty() {
        println!("no change");
    }
    println!(
        "{}  {}",
        if args.dry_run { "would be" } else { "ok" },
        summary(&timeline)
    );
    Ok(())
}

// ---- Helpers ----

fn parse_var_sets(vars: Option<&Path>, set: &[String]) -> Result<Vec<Map<String, Value>>> {
    let mut sets: Vec<Map<String, Value>> = match vars {
        None => vec![Map::new()],
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read {}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .with_context(|| format!("{} is not valid JSON", path.display()))?;
            match value {
                Value::Object(values) => vec![values],
                Value::Array(rows) if rows.iter().all(Value::is_object) && !rows.is_empty() => rows
                    .into_iter()
                    .filter_map(|row| row.as_object().cloned())
                    .collect(),
                _ => bail!("--vars must hold a JSON object, or a list of objects"),
            }
        }
    };
    for pair in set {
        let (name, value) = pair
            .split_once('=')
            .with_context(|| format!("--set expects NAME=VALUE, got {pair:?}"))?;
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.into()));
        for values in &mut sets {
            values.insert(name.to_owned(), value.clone());
        }
    }
    Ok(sets)
}

fn expand_bundle(
    loaded: &LoadedTemplate,
    values: &Map<String, Value>,
    which: &str,
) -> Result<TemplateBundle> {
    let scoped = if loaded.raw().get("$vars").is_some() {
        let declared = template::variables(loaded.raw())
            .map_err(|p| Invalid::from(Issue::new("invalid_template", "", p)))?;
        let names: BTreeSet<String> = declared.into_iter().map(|v| v.name).collect();
        values
            .iter()
            .filter(|(k, _)| names.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    } else {
        values.clone()
    };

    let filled = template::expand(loaded.raw(), &scoped).map_err(|problems| {
        Invalid(
            problems
                .into_iter()
                .map(|p| {
                    Issue::new(
                        "template_failed",
                        "",
                        format!("{which}{}: {p}", loaded.id()),
                    )
                })
                .collect(),
        )
    })?;

    TemplateBundle::from_value(filled).map_err(|error| {
        Invalid::from(Issue::new(
            "invalid_template",
            "",
            format!("{which}{}: {error}", loaded.id()),
        ))
        .into()
    })
}

fn inspect_provides(raw: &Value) -> TemplateProvides {
    let keys = |field: &str| -> Vec<String> {
        raw.get(field)
            .and_then(Value::as_object)
            .map(|obj| obj.keys().cloned().collect())
            .unwrap_or_default()
    };
    let tracks = raw
        .get("tracks")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    TemplateProvides {
        compositions: keys("compositions"),
        styles: keys("styles"),
        tracks,
        variants: keys("variants"),
    }
}

fn fetch_bytes(url: &str) -> Result<Vec<u8>> {
    if let Some(why) = remote::refused(url) {
        bail!("refusing to fetch {url}: {why}");
    }
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut config = String::new();
    let mut line = |name: &str, value: &str| {
        config.push_str(&format!("{name} = {}\n", quote(value)));
    };
    line("url", url);
    line("proto", "=https,http");
    line("max-redirs", "5");
    line("connect-timeout", "15");
    line("max-time", "30");
    line("max-filesize", &MAX_FETCH_BYTES.to_string());
    line(
        "user-agent",
        &format!("dukcut/{}", env!("CARGO_PKG_VERSION")),
    );

    let mut child = Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot run curl, which dukcut templates fetches with: install it")?;
    child
        .stdin
        .take()
        .context("cannot talk to curl")?
        .write_all(config.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.trim().replace(url, &remote::redact(url));
        return Err(anyhow!(
            "cannot fetch {}: {}",
            remote::redact(url),
            if said.is_empty() {
                "request failed"
            } else {
                &said
            }
        ));
    }
    Ok(output.stdout)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::default();
    hasher.update(bytes);
    hasher.hex()
}

fn verify_sha256(bytes: &[u8], expected: Option<&str>, path: &str) -> Result<()> {
    if let Some(want) = expected {
        let got = sha256_hex(bytes);
        anyhow::ensure!(
            got.eq_ignore_ascii_case(want),
            "checksum mismatch for {path}: expected {want}, got {got}"
        );
    }
    Ok(())
}

fn validate_relative_path(path: &str) -> Result<()> {
    anyhow::ensure!(
        !path.is_empty() && !path.starts_with('/') && !path.contains('\\'),
        "unsafe template path {path:?}"
    );
    for component in Path::new(path).components() {
        match component {
            Component::Normal(_) => {}
            _ => bail!("unsafe template path {path:?}"),
        }
    }
    Ok(())
}

fn safe_segment(s: &str) -> bool {
    !s.is_empty()
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn safe_ref(s: &str) -> bool {
    !s.is_empty()
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

fn read_timestamp(path: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(path).ok()?;
    let secs: u64 = text.trim().parse().ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

fn write_timestamp(path: &Path) -> Result<()> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    std::fs::write(path, secs.to_string())?;
    Ok(())
}

impl TemplateKindArg {
    pub fn into_kind(self) -> TemplateKind {
        match self {
            TemplateKindArg::Project => TemplateKind::Project,
            TemplateKindArg::Block => TemplateKind::Block,
        }
    }
}

impl MergePartArg {
    pub fn into_part(self) -> MergePart {
        match self {
            MergePartArg::Compositions => MergePart::Compositions,
            MergePartArg::Styles => MergePart::Styles,
            MergePartArg::Tracks => MergePart::Tracks,
            MergePartArg::Assets => MergePart::Assets,
            MergePartArg::Variants => MergePart::Variants,
            MergePartArg::Markers => MergePart::Markers,
            MergePartArg::Fonts => MergePart::Fonts,
        }
    }
}
