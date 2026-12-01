//! The `url` of an asset: which addresses are accepted, how one is shown
//! without the secrets it may carry, and the file name a download of it
//! gets. Nothing here reaches the network; `dukcut fetch` does.

/// Why `url` cannot be fetched, or `None` when it can: only `https://` and
/// `http://` addresses with a host, and no characters a URL cannot hold.
pub fn refused(url: &str) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    let rest = match (
        lower.strip_prefix("https://"),
        lower.strip_prefix("http://"),
    ) {
        (Some(_), _) => &url[8..],
        (_, Some(_)) => &url[7..],
        _ => {
            let scheme = url.split_once(':').map_or("none", |(scheme, _)| scheme);
            return Some(format!(
                "only https:// and http:// addresses are fetched, and this one's scheme is {scheme:?}"
            ));
        }
    };
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\' | '<' | '>'))
    {
        return Some("the address holds spaces, quotes or control characters".into());
    }
    if host_port(rest).0.is_empty() {
        return Some("the address names no host".into());
    }
    None
}

/// The host (without brackets around an IPv6 address) and port of `url`,
/// an address [`refused`] accepts.
pub fn host_and_port(url: &str) -> (String, u16) {
    let https = url.to_ascii_lowercase().starts_with("https://");
    let rest = if https { &url[8..] } else { &url[7..] };
    let (host, port) = host_port(rest);
    (
        host.to_string(),
        port.unwrap_or(if https { 443 } else { 80 }),
    )
}

/// The host and port in what follows `scheme://`.
fn host_port(rest: &str) -> (&str, Option<u16>) {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if let Some(inside) = authority.strip_prefix('[') {
        let (host, after) = inside.split_once(']').unwrap_or((inside, ""));
        return (
            host,
            after.strip_prefix(':').and_then(|port| port.parse().ok()),
        );
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()),
        None => (authority, None),
    }
}

/// `url` as it may be printed: a `user:password@` replaced by `***@`,
/// values of the query that look like credentials (a key naming a token,
/// a key, a signature, a secret, a password or a session, or a value of 16
/// characters or more) replaced by `***`, and no fragment.
pub fn redact(url: &str) -> String {
    let url = url.split('#').next().unwrap_or("");
    let (before, query) = match url.split_once('?') {
        Some((before, query)) => (before, Some(query)),
        None => (url, None),
    };
    let mut shown = match before.split_once("://") {
        Some((scheme, rest)) => {
            let end = rest.find('/').unwrap_or(rest.len());
            let (authority, path) = rest.split_at(end);
            match authority.rsplit_once('@') {
                Some((_, host)) => format!("{scheme}://***@{host}{path}"),
                None => before.to_string(),
            }
        }
        None => before.to_string(),
    };
    if let Some(query) = query {
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, value)) if secret(key, value) => format!("{key}=***"),
                _ => pair.to_string(),
            })
            .collect();
        shown.push('?');
        shown.push_str(&pairs.join("&"));
    }
    shown
}

fn secret(key: &str, value: &str) -> bool {
    let key = key.to_ascii_lowercase();
    const NAMES: [&str; 10] = [
        "token",
        "key",
        "sig",
        "secret",
        "pass",
        "auth",
        "session",
        "credential",
        "x-amz-",
        "code",
    ];
    value.len() >= 16 || NAMES.iter().any(|name| key.contains(name))
}

/// The file name a download of `url` is kept under: the last segment of
/// its path made safe (letters, digits, `-`, `_` and `.` only, no leading
/// dot, at most 60 characters), then `-` and 8 hex digits of the URL's
/// SHA-256, so two addresses never share a name, then the extension: the
/// segment's own, or `extension` (from the server's `Content-Type`) when it
/// has none. It never holds a path separator or `..`.
pub fn file_name(url: &str, extension: Option<&str>) -> String {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .split_once("://")
        .map_or("", |(_, rest)| rest);
    let path = path.split_once('/').map_or("", |(_, path)| path);
    let last = path.rsplit('/').next().unwrap_or("");
    let decoded = percent_decoded(last);
    let last = decoded.rsplit(['/', '\\']).next().unwrap_or("");
    let safe: String = last
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                true => c,
                false => '_',
            },
        )
        .collect();
    let (stem, own) = match safe.rsplit_once('.') {
        Some((stem, ext))
            if !ext.is_empty()
                && ext.len() <= 5
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem.to_string(), Some(ext.to_ascii_lowercase()))
        }
        _ => (safe.clone(), None),
    };
    let mut stem = stem.replace("..", "_");
    stem = stem.trim_start_matches(['.', '-']).to_string();
    stem.truncate(60);
    if stem.is_empty() {
        stem = "download".into();
    }
    let hash = &crate::sha256::hex(url.as_bytes())[..8];
    match own.or_else(|| extension.map(str::to_string)) {
        Some(ext) => format!("{stem}-{hash}.{ext}"),
        None => format!("{stem}-{hash}"),
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let digits = bytes
            .get(at + 1..at + 3)
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if let (b'%', Some(byte)) = (bytes[at], digits) {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The extension a file of `content_type` is given when its address has
/// none, so that what reads it by its extension knows what it is.
pub fn extension_of(content_type: &str) -> Option<&'static str> {
    let kind = content_type.split(';').next()?.trim().to_ascii_lowercase();
    Some(match kind.as_str() {
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "audio/mpeg" => "mp3",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/aac" => "aac",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/ogg" => "ogg",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_addresses_with_a_host() {
        assert_eq!(refused("https://example.com/a.mp4"), None);
        assert_eq!(refused("HTTP://example.com:8080/a.mp4"), None);
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/a.mp4",
            "a.mp4",
            "https:///a.mp4",
            "https://exa mple.com/a.mp4",
        ] {
            assert!(refused(bad).is_some(), "{bad}");
        }
        assert_eq!(
            host_and_port("https://u:p@[::1]:8443/x"),
            ("::1".to_string(), 8443)
        );
        assert_eq!(
            host_and_port("http://example.com/x?y=z@w"),
            ("example.com".to_string(), 80)
        );
    }

    #[test]
    fn redacts_credentials() {
        assert_eq!(
            redact("https://me:hunter2@example.com/a.mp4?X-Amz-Signature=abc&w=640#t=3"),
            "https://***@example.com/a.mp4?X-Amz-Signature=***&w=640"
        );
        assert_eq!(
            redact("https://example.com/a.mp4?v=0123456789abcdef0123"),
            "https://example.com/a.mp4?v=***"
        );
        assert_eq!(
            redact("https://example.com/a.mp4"),
            "https://example.com/a.mp4"
        );
    }

    #[test]
    fn file_names_stay_in_their_folder() {
        let name = file_name("https://example.com/stock/Clip%20One.MP4?x=1", None);
        assert!(
            name.starts_with("Clip_One-") && name.ends_with(".mp4"),
            "{name}"
        );
        for url in [
            "https://example.com/..%2F..%2Fetc%2Fpasswd",
            "https://example.com/a/..",
            "https://example.com/.hidden",
            "https://example.com/%2e%2e%5c%2e%2e%5cwin.ini",
            "https://example.com/",
        ] {
            let name = file_name(url, Some("png"));
            assert!(
                !name.contains('/')
                    && !name.contains('\\')
                    && !name.contains("..")
                    && !name.starts_with('.'),
                "{url} -> {name}"
            );
        }
        assert!(file_name("https://example.com/logo", Some("png")).ends_with(".png"));
        assert_ne!(
            file_name("https://a.com/x.mp4", None),
            file_name("https://b.com/x.mp4", None)
        );
    }
}
