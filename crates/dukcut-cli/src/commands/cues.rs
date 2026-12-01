//! Cue files given to `dukcut subtitles`: checked alone or as the
//! translation of another (`--against`), before they are used or with
//! `--check` instead.

use std::path::Path;

use anyhow::{Context, Result};
use dukcut_core::Issue;
use dukcut_core::cues::{CueFile, Finding, Limits, Severity, check};

use crate::cli::SubtitlesArgs;
use crate::common::Invalid;
use crate::output::{self, CueReport, Yes};

/// Reads the cue file at `path`, or says it is not one.
fn read(path: &Path, flag: &str) -> Result<CueFile> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    if !CueFile::detect(&text) {
        let issue = Issue {
            hint: Some(
                "`dukcut subtitles PROJECT --export cues.json` writes one to translate".into(),
            ),
            ..Issue::new(
                "invalid_argument",
                "",
                format!("{flag}{}: not a cue file", path.display()),
            )
        };
        return Err(Invalid::from(issue).into());
    }
    CueFile::parse(&text).map_err(|error| {
        let issue = Issue {
            hint: Some(r#"a cue file is {"language": "es", "cues": [{"id": 1, "start": 0.5, "end": 2.0, "text": "..."}]}"#.into()),
            ..Issue::new("invalid_cues", "", format!("{}: {error}", path.display()))
        };
        Invalid::from(issue).into()
    })
}

/// The findings as issues, for a refusal: each at its cue.
fn issues(findings: &[Finding]) -> Vec<Issue> {
    findings
        .iter()
        .map(|finding| Issue {
            hint: Some(finding.hint.clone()),
            ..Issue::new(
                finding.code,
                finding.id.map_or(String::new(), |id| format!("/cues/{id}")),
                match finding.severity {
                    Severity::Error => finding.message.clone(),
                    Severity::Warning => format!("warning: {}", finding.message),
                },
            )
        })
        .collect()
}

/// What is wrong with FILE (as a translation of `--against`), when it is
/// a cue file: errors refuse it, and warnings come back as notes. Nothing
/// for any other kind of file.
pub fn checked_notes(args: &SubtitlesArgs) -> Result<Vec<String>> {
    let Some(file) = &args.file else {
        return Ok(Vec::new());
    };
    let text = std::fs::read_to_string(file).unwrap_or_default();
    if !CueFile::detect(&text) {
        anyhow::ensure!(
            args.against.is_none(),
            "--against checks a cue file; {} is not one",
            file.display()
        );
        return Ok(Vec::new());
    }
    let cues = read(file, "")?;
    let source = match &args.against {
        Some(path) => Some(read(path, "--against ")?),
        None => None,
    };
    let findings = check(&cues, source.as_ref(), &Limits::default());
    if findings.iter().any(|f| f.severity == Severity::Error) {
        return Err(Invalid(issues(&findings)).into());
    }
    Ok(findings
        .iter()
        .map(|finding| format!("{}: {}", finding.code, finding.message))
        .collect())
}

/// `dukcut subtitles PROJECT CUES --check [--against SOURCE]`.
pub fn check_command(args: &SubtitlesArgs, as_json: bool) -> Result<()> {
    let file = args.file.as_ref().expect("--check requires FILE");
    let cues = read(file, "")?;
    let source = match &args.against {
        Some(path) => Some(read(path, "--against ")?),
        None => None,
    };
    let findings = check(&cues, source.as_ref(), &Limits::default());
    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count();
    if errors > 0 {
        return Err(Invalid(issues(&findings)).into());
    }
    let report = CueReport {
        ok: Yes,
        file: file.clone(),
        against: args.against.clone(),
        cues: cues.cues.len(),
        errors,
        warnings: findings.len() - errors,
        findings,
    };
    if as_json {
        output::print(&report);
        return Ok(());
    }
    for finding in &report.findings {
        println!("warning  {}  {}", finding.code, finding.message);
        println!("         hint: {}", finding.hint);
    }
    let against = report
        .against
        .as_ref()
        .map_or(String::new(), |path| format!(" against {}", path.display()));
    println!(
        "checked  {}{against}  {} cues, {} warnings",
        file.display(),
        report.cues,
        report.warnings
    );
    Ok(())
}

/// The language a cue file or transcript says it is in.
pub fn file_language(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    if CueFile::detect(&text) {
        return CueFile::parse(&text).ok()?.language;
    }
    dukcut_core::transcript::Transcript::parse(&text)
        .ok()?
        .language
}
