//! `dukcut update`: puts a release in place of this binary.

use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::output::{self, Updated, Yes};

/// The script `curl … | sh` runs to install dukcut, built in so an update
/// needs nothing the first install did not (sh, curl, tar, a checksum tool),
/// and takes the same token while the repository is private.
const INSTALL_SCRIPT: &str = include_str!("../../../../install.sh");

/// Installs the latest release, or `tag`, where this dukcut is, unless that
/// is the version already there.
pub fn update_command(tag: Option<&str>, as_json: bool) -> Result<()> {
    // Through any symlink, so the file it points to is replaced, not the link.
    let exe = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .context("cannot tell where this dukcut is")?;
    let dir = exe.parent().context("cannot tell where this dukcut is")?;
    let mut script = Command::new("sh");
    script.arg("-c").arg(INSTALL_SCRIPT).arg("install.sh");
    script.arg("--dir").arg(dir);
    if let Some(tag) = tag {
        let tag = if tag.starts_with('v') {
            tag.to_string()
        } else {
            format!("v{tag}")
        };
        script.args(["--version", &tag]);
    }
    let ran = script.output().context("cannot run sh")?;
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
