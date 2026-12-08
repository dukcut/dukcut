//! `dukcut update`: puts a release in place of this binary.

use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};

use crate::output::{self, Updated, Yes};

/// The script `curl … | sh` runs to install dukcut, built in so an update
/// needs nothing the first install did not (sh, curl, tar, a checksum tool).
#[cfg(not(windows))]
const INSTALL_SCRIPT: &str = include_str!("../../../../install.sh");

/// The PowerShell script `irm … | iex` runs on Windows, built in for updates.
#[cfg(windows)]
const INSTALL_SCRIPT_PS1: &str = include_str!("../../../../install.ps1");

#[cfg(not(windows))]
fn run_installer(dir: &Path, tag: Option<&str>) -> Result<Output> {
    let mut script = Command::new("sh");
    script.arg("-c").arg(INSTALL_SCRIPT).arg("install.sh");
    script.arg("--dir").arg(dir);
    if let Some(tag) = tag {
        script.args(["--version", tag]);
    }
    script.output().context("cannot run sh")
}

#[cfg(windows)]
fn run_installer(dir: &Path, tag: Option<&str>) -> Result<Output> {
    // `canonicalize()` on Windows adds a verbatim `\\?\` prefix that
    // PowerShell's `-Dir` and `PATH` comparisons do not expect.
    let dir_str = dir.to_string_lossy();
    let clean_dir = dir_str.strip_prefix(r"\\?\").unwrap_or(&dir_str);
    let temp = std::env::temp_dir().join(format!("dukcut-update-{}.ps1", std::process::id()));
    std::fs::write(&temp, INSTALL_SCRIPT_PS1)
        .with_context(|| format!("cannot write {}", temp.display()))?;
    let mut script = Command::new("powershell");
    script.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ]);
    script.arg(&temp);
    script.args(["-Dir", clean_dir]);
    if let Some(tag) = tag {
        script.args(["-Version", tag]);
    }
    let output = script.output().context("cannot run powershell");
    let _ = std::fs::remove_file(&temp);
    output
}

/// Installs the latest release, or `tag`, where this dukcut is, unless that
/// is the version already there.
pub fn update_command(tag: Option<&str>, as_json: bool) -> Result<()> {
    // Through any symlink, so the file it points to is replaced, not the link.
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .context("cannot tell where this dukcut is")?;
    let dir = exe.parent().context("cannot tell where this dukcut is")?;
    let normalized_tag = tag.map(|tag| {
        if tag.starts_with('v') {
            tag.to_string()
        } else {
            format!("v{tag}")
        }
    });
    let ran = run_installer(dir, normalized_tag.as_deref())?;
    if !ran.status.success() {
        // The script's own message is its last line, after curl's.
        let said = String::from_utf8_lossy(&ran.stderr);
        let last = said.lines().rfind(|line| !line.trim().is_empty());
        bail!(
            "{}",
            last.unwrap_or("the install script failed")
                .trim_start_matches("dukcut install: ")
        );
    }
    let asked = Command::new(&exe)
        .arg("--version")
        .output()
        .with_context(|| format!("cannot run {}", exe.display()))?;
    let said = String::from_utf8_lossy(&asked.stdout);
    let version = said.trim().trim_start_matches("dukcut ").to_string();
    if as_json {
        output::print(&Updated {
            ok: Yes,
            path: exe,
            previous: env!("CARGO_PKG_VERSION").to_string(),
            version,
        });
    } else {
        // What was installed where; not the script's advice on PATH, which
        // the dukcut that ran this is already found through.
        let said = String::from_utf8_lossy(&ran.stdout);
        println!("{}", said.lines().next().unwrap_or_default());
    }
    Ok(())
}
