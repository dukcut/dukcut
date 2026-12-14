//! `fetch`: downloads the assets that name a `url` into the project's
//! media folder, so that it renders offline, and writes where they are.
//!
//! Downloads go through `curl`, as `dukcut update` does, one request per
//! redirect: dukcut follows each redirect itself, so that every address it
//! reaches is checked (its scheme, no step down from https to http, and
//! the addresses its host resolves to) and curl is pinned to the address
//! that was checked.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow};
use dukcut_core::edit::Op;
use dukcut_core::project::Asset;
use dukcut_core::sha256::Sha256;
use dukcut_core::{Issue, remote};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::cli::FetchArgs;
use crate::commands::edit::Editing;
use crate::common::{Hinted, Invalid};
use crate::output::{self, FetchAnswer, FetchedAsset, Yes};

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;

/// What the server said about a file, to ask it later whether it changed.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Validators {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_modified: Option<String>,
}

/// The limits a download is held to.
struct Limits {
    max_bytes: u64,
    timeout: Option<u64>,
    allow_private: bool,
}

/// What a download ended with.
enum Fetched {
    /// A file, in a temporary place in the download folder.
    File {
        temporary: PathBuf,
        content_type: Option<String>,
        validators: Validators,
    },
    /// The server said the file had not changed.
    NotModified,
}

/// `dukcut fetch`.
pub fn fetch_command(args: &FetchArgs, as_json: bool) -> Result<()> {
    let project = dukcut_engine::read(&args.project).map_err(Invalid)?;
    let base = match args.project.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    for id in &args.assets {
        let issue = match project.assets.get(id) {
            None => Issue::new("unknown_asset", "", format!("no asset named {id:?}"))
                .with_hint("name an asset of the project with --asset"),
            Some(asset) if asset.url.is_none() => Issue::new(
                "no_url",
                format!("/assets/{id}"),
                format!("asset {id} has no url to fetch"),
            )
            .with_hint("give it a url with set_asset, or leave --asset out"),
            Some(_) => continue,
        };
        return Err(Invalid::from(issue).into());
    }
    let wanted: Vec<(&String, &Asset, &str)> = project
        .assets
        .iter()
        .filter(|(id, _)| args.assets.is_empty() || args.assets.contains(id))
        .filter_map(|(id, asset)| Some((id, asset, asset.url.as_deref()?)))
        .collect();
    for (id, _, url) in &wanted {
        if let Some(why) = remote::refused(url) {
            return Err(Invalid::from(
                Issue::new(
                    "invalid_url",
                    format!("/assets/{id}/url"),
                    format!("asset {id}: {why}"),
                )
                .with_hint("give an https:// address"),
            )
            .into());
        }
    }
    let folder = match &args.into {
        Some(folder) => folder.clone(),
        None if base.join("media").is_dir() => base.join("media"),
        None => base.join(".dukcut").join("downloads"),
    };
    let limits = Limits {
        max_bytes: args.max_size.saturating_mul(1 << 20),
        timeout: args.timeout,
        allow_private: args.allow_private
            || std::env::var("DUKCUT_FETCH_ALLOW_PRIVATE").is_ok_and(|value| value == "1"),
    };
    let remembered_at = base.join(".dukcut").join("fetched.json");
    let read_validators = || -> BTreeMap<String, Validators> {
        std::fs::read_to_string(&remembered_at)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    };
    let remembered = read_validators();
    let mut staged = Vec::new();
    let mut answers = Vec::new();
    let mut failure = None;
    for (id, asset, url) in wanted {
        let present = !asset.path.is_empty() && base.join(&asset.path).is_file();
        let mut answer = FetchedAsset {
            id: id.clone(),
            url: remote::redact(url),
            status: String::new(),
            path: (!asset.path.is_empty()).then(|| asset.path.clone()),
            bytes: None,
            sha256: None,
        };
        if present && !args.update {
            answer.status = "present".into();
            answers.push(answer);
            continue;
        }
        if args.dry_run {
            answer.status = "would_download".into();
            answers.push(answer);
            continue;
        }
        let asked = present
            .then(|| remembered.get(&asset.path).cloned())
            .flatten();
        let got = std::fs::create_dir_all(&folder)
            .with_context(|| format!("cannot create {}", folder.display()))
            .and_then(|()| download(url, &folder, &limits, asked.as_ref()))
            .and_then(|fetched| match fetched {
                Fetched::NotModified => Ok(None),
                Fetched::File {
                    temporary,
                    content_type,
                    validators,
                } => stage(
                    id,
                    asset,
                    url,
                    &temporary,
                    content_type.as_deref(),
                    staged.len(),
                )
                .map(|kept| Some((kept, validators))),
            });
        match got {
            Ok(None) => {
                answer.status = "unchanged".into();
                answers.push(answer);
            }
            Ok(Some((kept, validators))) => {
                answer.status = if present { "updated" } else { "downloaded" }.into();
                staged.push((answers.len(), kept, validators));
                answers.push(answer);
            }
            Err(error) => {
                failure = Some(about(error, id));
                break;
            }
        }
    }
    // Only publish checked files after re-reading the project under its lock.
    // Keep successes preceding a transfer failure, as for a partial repair.
    let (saved, changes) = if staged.is_empty() {
        (false, Vec::new())
    } else {
        let editing = Editing::open(&args.project, false)?;
        let current = editing.project()?;
        for (index, _, _) in &staged {
            let id = &answers[*index].id;
            let original = &project.assets[id];
            if !current.assets.get(id).is_some_and(|asset| {
                asset.url == original.url
                    && asset.sha256 == original.sha256
                    && asset.path == original.path
                    && asset.fingerprint == original.fingerprint
            }) {
                return Err(Invalid::from(
                    Issue::new(
                        "revision_conflict",
                        format!("/assets/{id}"),
                        format!("asset {id} changed during download"),
                    )
                    .with_hint("review the asset and fetch again"),
                )
                .into());
            }
        }
        let mut remembered = read_validators();
        let mut ops = Vec::new();
        for (index, kept, validators) in staged {
            let answer = &mut answers[index];
            if let Err(error) = std::fs::rename(&kept.temporary, &kept.target)
                .with_context(|| format!("cannot write {}", kept.target.display()))
            {
                // Record files already published before reporting this failure.
                failure = Some(error);
                break;
            }
            let path = written_path(&kept.target, &base);
            answer.bytes = Some(kept.bytes);
            answer.sha256 = Some(kept.sha256.clone());
            remembered.insert(path.clone(), validators);
            let mut fields = Map::new();
            fields.insert("path".into(), Value::String(path.clone()));
            fields.insert(
                "fingerprint".into(),
                serde_json::to_value(&kept.fingerprint)?,
            );
            ops.push(Op::SetAsset {
                id: answer.id.clone(),
                fields,
            });
            answer.path = Some(path);
        }
        let result = editing.save_ops(&ops)?;
        // Validators are a convenience for --update.
        let _ = std::fs::write(&remembered_at, serde_json::to_string_pretty(&remembered)?);
        result
    };
    if let Some(error) = failure {
        return Err(error);
    }
    if as_json {
        output::print(&FetchAnswer {
            ok: Yes,
            saved,
            folder: written_path(&folder, &base),
            assets: answers,
            changes,
        });
        return Ok(());
    }
    if answers.is_empty() {
        println!("no asset has a url");
    }
    for answer in &answers {
        let path = answer.path.as_deref().unwrap_or("-");
        match (&answer.sha256, answer.bytes) {
            (Some(sha), Some(bytes)) => println!(
                "{}  {}  {path}  {bytes} bytes  sha256 {sha}",
                answer.id, answer.status
            ),
            _ => println!("{}  {}  {path}  {}", answer.id, answer.status, answer.url),
        }
    }
    if saved {
        println!("saved  {}", args.project.display());
    }
    Ok(())
}

/// `error`, said of asset `id`.
fn about(error: anyhow::Error, id: &str) -> anyhow::Error {
    match error.downcast::<Invalid>() {
        Ok(Invalid(issues)) => Invalid(
            issues
                .into_iter()
                .map(|mut issue| {
                    if issue.path.is_empty() {
                        issue.path = format!("/assets/{id}/url");
                        issue.message = format!("asset {id}: {}", issue.message);
                    }
                    issue
                })
                .collect(),
        )
        .into(),
        Err(error) => error.context(format!("asset {id}")),
    }
}

/// Checked media, kept off the final path until the project lock is held.
struct Staged {
    temporary: PathBuf,
    target: PathBuf,
    bytes: u64,
    sha256: String,
    fingerprint: dukcut_core::project::Fingerprint,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.temporary);
    }
}

fn stage(
    id: &str,
    asset: &Asset,
    url: &str,
    temporary: &Path,
    content_type: Option<&str>,
    index: usize,
) -> Result<Staged> {
    let name = remote::file_name(url, content_type.and_then(remote::extension_of));
    let probe_as = temporary.with_file_name(format!(".part-{}-{index}-{name}", std::process::id()));
    let checked = (|| -> Result<Staged> {
        let bytes = std::fs::metadata(temporary)?.len();
        if bytes == 0 {
            return Err(refusal("fetch_empty", id, "the server sent an empty file"));
        }
        let sha256 = sha_of(temporary)?;
        if let Some(pinned) = &asset.sha256
            && !pinned.eq_ignore_ascii_case(&sha256)
        {
            return Err(Invalid::from(
                Issue::new(
                    "sha256_mismatch",
                    format!("/assets/{id}/sha256"),
                    format!("asset {id}: the file downloaded has sha256 {sha256}, not {pinned}"),
                )
                .with_hint("the file at the address changed, or is not the one pinned: check it, then set sha256 to the new hash or remove it"),
            )
            .into());
        }
        // Read under its own extension, which is what some formats are
        // known by.
        std::fs::rename(temporary, &probe_as)?;
        let readable = dukcut_media::probe(&probe_as).is_ok() || is_svg_file(&probe_as);
        if !readable {
            return Err(refusal(
                "fetch_not_media",
                id,
                "what the address gave is not a video, sound or image dukcut can read",
            ));
        }
        let fingerprint = dukcut_engine::fingerprint::of(&probe_as)?;
        Ok(Staged {
            temporary: probe_as.clone(),
            target: temporary.with_file_name(name),
            bytes,
            sha256,
            fingerprint,
        })
    })();
    if checked.is_err() {
        let _ = std::fs::remove_file(&probe_as);
        let _ = std::fs::remove_file(temporary);
    }
    checked
}

/// Whether the file at `path` is an SVG document, which is drawn rather
/// than probed.
fn is_svg_file(path: &Path) -> bool {
    let mut head = [0; 4096];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .unwrap_or(0);
    dukcut_media::svg::is_svg(path) && String::from_utf8_lossy(&head[..read]).contains("<svg")
}

/// `target` as an asset's path: relative to the project's folder when it
/// is in it, absolute otherwise.
pub fn written_path(target: &Path, base: &Path) -> String {
    let full = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    let home = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
    match full.strip_prefix(&home) {
        Ok(inside) => inside
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => full.display().to_string(),
    }
}

/// The SHA-256 of the file at `path`.
fn sha_of(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut sha = Sha256::default();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(sha.hex());
        }
        sha.update(&buffer[..read]);
    }
}

/// A download refused or failed for a reason the project's address is at
/// fault for.
fn refusal(code: &'static str, id: &str, message: impl Into<String>) -> anyhow::Error {
    let hint = "check the address gives the file itself, not a web page about it";
    Invalid::from(Issue::new(code, format!("/assets/{id}/url"), message).with_hint(hint)).into()
}

/// Whether `ip` is on this machine, a private or shared network, or
/// otherwise not a public address.
fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| private(IpAddr::V4(v4)))
        }
    }
}

/// Downloads `url` into a temporary file in `folder`, following redirects
/// one by one and checking each address first.
fn download(
    url: &str,
    folder: &Path,
    limits: &Limits,
    asked: Option<&Validators>,
) -> Result<Fetched> {
    let mut current = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        if let Some(why) = remote::refused(&current) {
            return Err(refused(format!(
                "a redirect leads to {}: {why}",
                remote::redact(&current)
            )));
        }
        let (host, port) = remote::host_and_port(&current);
        let addresses: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => (host.as_str(), port)
                .to_socket_addrs()
                .with_context(|| format!("cannot find the address of {host}"))?
                .map(|address| address.ip())
                .collect(),
        };
        let Some(&address) = addresses.first() else {
            return Err(anyhow!("cannot find the address of {host}"));
        };
        if !limits.allow_private && addresses.iter().any(|ip| private(*ip)) {
            return Err(Invalid::from(
                Issue::new(
                    "fetch_refused_private",
                    "",
                    format!(
                        "{} is on this machine or a private network ({address})",
                        remote::redact(&current)
                    ),
                )
                .with_hint("pass --allow-private (or set DUKCUT_FETCH_ALLOW_PRIVATE=1) only if you trust the project"),
            )
            .into());
        }
        let temporary = folder.join(format!(".download-{}.part", std::process::id()));
        let headers = folder.join(format!(".download-{}.headers", std::process::id()));
        let pinned = match host.parse::<IpAddr>() {
            Ok(_) => None,
            Err(_) => Some(match address {
                IpAddr::V4(v4) => format!("{host}:{port}:{v4}"),
                IpAddr::V6(v6) => format!("{host}:{port}:[{v6}]"),
            }),
        };
        let answer = curl(
            &current,
            &temporary,
            &headers,
            pinned.as_deref(),
            limits,
            asked,
        );
        let said = std::fs::read_to_string(&headers).unwrap_or_default();
        let _ = std::fs::remove_file(&headers);
        if let Err(error) = answer {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
        let response = Response::parse(&said);
        match response.status {
            200 => {
                let got = std::fs::metadata(&temporary).map_or(0, |metadata| metadata.len());
                if got > limits.max_bytes {
                    let _ = std::fs::remove_file(&temporary);
                    return Err(too_large(limits));
                }
                if let Some(length) = response.length
                    && length != got
                {
                    let _ = std::fs::remove_file(&temporary);
                    return Err(anyhow!(
                        "the server said {length} bytes and sent {got}; try again"
                    ));
                }
                return Ok(Fetched::File {
                    temporary,
                    content_type: response.content_type,
                    validators: response.validators,
                });
            }
            304 if asked.is_some() => {
                let _ = std::fs::remove_file(&temporary);
                return Ok(Fetched::NotModified);
            }
            301 | 302 | 303 | 307 | 308 => {
                let _ = std::fs::remove_file(&temporary);
                let Some(location) = response.location else {
                    return Err(anyhow!("the server redirected without saying where"));
                };
                current = next_hop(&current, &location).map_err(refused)?;
            }
            status => {
                let _ = std::fs::remove_file(&temporary);
                return Err(Invalid::from(
                    Issue::new(
                        "fetch_status",
                        "",
                        format!("{} answered {status}", remote::redact(&current)),
                    )
                    .with_hint("check the address; a signed link may have expired"),
                )
                .into());
            }
        }
    }
    Err(refused(format!(
        "{} redirects more than {MAX_REDIRECTS} times",
        remote::redact(url)
    )))
}

fn refused(message: String) -> anyhow::Error {
    Invalid::from(Issue::new("fetch_refused_redirect", "", message).with_hint(
        "dukcut follows at most 5 redirects, only to http(s) addresses, and never from https to http: use the final https:// address",
    ))
    .into()
}

fn too_large(limits: &Limits) -> anyhow::Error {
    Invalid::from(
        Issue::new(
            "fetch_too_large",
            "",
            format!("the file is larger than {} MB", limits.max_bytes >> 20),
        )
        .with_hint("pass --max-size with a larger number of megabytes"),
    )
    .into()
}

/// Where a redirect from `current` to `location` leads, or why it is not
/// followed: to anything but http(s), or from https down to http.
fn next_hop(current: &str, location: &str) -> Result<String, String> {
    let next = resolve_location(current, location);
    if let Some(why) = remote::refused(&next) {
        return Err(format!(
            "{} redirects to {}: {why}",
            remote::redact(current),
            remote::redact(&next)
        ));
    }
    if current.to_ascii_lowercase().starts_with("https://")
        && next.to_ascii_lowercase().starts_with("http://")
    {
        return Err(format!(
            "{} redirects from https to http, which is not followed",
            remote::redact(current)
        ));
    }
    Ok(next)
}

/// The address a redirect's `Location` names, from the address it came
/// from.
fn resolve_location(from: &str, location: &str) -> String {
    let location = location.trim();
    if location.contains("://")
        || location.split(':').next().is_some_and(|scheme| {
            !scheme.is_empty()
                && !scheme.contains('/')
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                && location.len() > scheme.len()
        })
    {
        return location.to_string();
    }
    let (scheme, rest) = from.split_once("://").unwrap_or(("https", from));
    if let Some(network) = location.strip_prefix("//") {
        return format!("{scheme}://{network}");
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    format!("{scheme}://{authority}{directory}/{location}")
}

/// The parts of a response's headers that matter here.
#[derive(Default)]
struct Response {
    status: u16,
    location: Option<String>,
    content_type: Option<String>,
    length: Option<u64>,
    validators: Validators,
}

impl Response {
    /// The last response in `text`, the headers curl wrote.
    fn parse(text: &str) -> Response {
        let mut response = Response::default();
        for line in text.lines() {
            let line = line.trim_end();
            if line.starts_with("HTTP/") {
                response = Response {
                    status: line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|status| status.parse().ok())
                        .unwrap_or(0),
                    ..Response::default()
                };
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim().to_string();
            match name.trim().to_ascii_lowercase().as_str() {
                "location" => response.location = Some(value),
                "content-type" => response.content_type = Some(value),
                "content-length" => response.length = value.parse().ok(),
                "etag" => response.validators.etag = Some(value),
                "last-modified" => response.validators.last_modified = Some(value),
                _ => {}
            }
        }
        response
    }
}

/// Runs curl for one request, without following redirects, its options
/// given on its standard input so that the address (and the credentials it
/// may hold) is not on a command line other users can see.
fn curl(
    url: &str,
    output: &Path,
    headers: &Path,
    pinned: Option<&str>,
    limits: &Limits,
    asked: Option<&Validators>,
) -> Result<()> {
    let quote = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut config = String::new();
    let mut line = |name: &str, value: &str| {
        config.push_str(&format!("{name} = {}\n", quote(value)));
    };
    line("url", url);
    line("output", &output.display().to_string());
    line("dump-header", &headers.display().to_string());
    line("proto", "=http,https");
    line("max-redirs", "0");
    line("connect-timeout", "30");
    line("speed-limit", "1");
    line("speed-time", "60");
    line("max-filesize", &limits.max_bytes.to_string());
    line(
        "user-agent",
        &format!("dukcut/{}", env!("CARGO_PKG_VERSION")),
    );
    if let Some(seconds) = limits.timeout {
        line("max-time", &seconds.to_string());
    }
    if let Some(pinned) = pinned {
        line("resolve", pinned);
    }
    if let Some(asked) = asked {
        if let Some(etag) = &asked.etag {
            line("header", &format!("If-None-Match: {etag}"));
        }
        if let Some(modified) = &asked.last_modified {
            line("header", &format!("If-Modified-Since: {modified}"));
        }
    }
    // -q first: no ~/.curlrc may change what is fetched or where.
    let mut child = Command::new("curl")
        .args(["-q", "--silent", "--show-error", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot run curl, which dukcut fetch downloads with: install it")?;
    child
        .stdin
        .take()
        .context("cannot talk to curl")?
        .write_all(config.as_bytes())?;
    let ran = child.wait_with_output()?;
    match ran.status.code() {
        Some(0) => Ok(()),
        Some(63) => Err(too_large(limits)),
        code => {
            let said = String::from_utf8_lossy(&ran.stderr);
            // curl names the address it was given; say it without secrets.
            let said = said.trim().replace(url, &remote::redact(url));
            Err(anyhow!(
                "cannot download {}: {} (curl exit {})",
                remote::redact(url),
                if said.is_empty() { "no answer" } else { &said },
                code.map_or("signal".into(), |code| code.to_string())
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "2606:2800:220:1::1", "100.128.0.1"] {
            assert!(!private(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn redirects_resolve_against_where_they_came_from() {
        let from = "https://a.com/x/y.mp4?s=1";
        assert_eq!(resolve_location(from, "/z.mp4"), "https://a.com/z.mp4");
        assert_eq!(resolve_location(from, "z.mp4"), "https://a.com/x/z.mp4");
        assert_eq!(resolve_location(from, "//b.com/z"), "https://b.com/z");
        assert_eq!(resolve_location(from, "http://b.com/z"), "http://b.com/z");
        assert_eq!(
            resolve_location(from, "file:///etc/passwd"),
            "file:///etc/passwd"
        );
        assert!(next_hop(from, "http://a.com/y.mp4").is_err());
        assert!(next_hop(from, "file:///etc/passwd").is_err());
        assert!(next_hop(from, "ftp://a.com/y.mp4").is_err());
        assert_eq!(
            next_hop("http://a.com/x", "https://a.com/y").unwrap(),
            "https://a.com/y"
        );
    }
}
