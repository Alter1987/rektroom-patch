//! Where the game's requests go: the discovery host rewrite, the service-domain scope used for
//! certificate and image checks, and the voice server's public key.

/// ASCII lower case, as the patch compares host names.
pub fn lower(value: &str) -> String {
    value.to_ascii_lowercase()
}

/// A restricted ASCII host name: dot-separated labels of `a-z`, `0-9` and `-`, no label starting
/// or ending with `-`, no trailing dot, at most 253 characters. No credentials, no IPv6 brackets.
pub fn host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.ends_with('.') {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    })
}

/// `host:port`, with the host lowered and the port 1-65535.
pub fn endpoint(value: &str) -> Option<(String, String)> {
    let split = value.rfind(':')?;
    let host_part = lower(&value[..split]);
    let port = &value[split + 1..];
    if !host(&host_part) || port.is_empty() || port.len() > 5 || !port.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let number: u32 = port.parse().ok()?;
    (1..=65535).contains(&number).then(|| (host_part, port.to_owned()))
}

/// A URL split only as far as its scheme and authority. Path, query and fragment bytes are kept
/// untouched by rewrites: they may hold signed data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Url {
    pub scheme: String,
    pub host: String,
    pub port: String,
    pub authority_start: usize,
    pub authority_end: usize,
}

/// Parses `http`, `https`, `ws` and `wss` URLs whose authority is a [`host`] with an optional port.
/// Anything else (credentials, IPv6, other schemes) is refused rather than normalised.
pub fn parse_url(value: &str) -> Option<Url> {
    let split = value.find("://")?;
    let scheme = lower(&value[..split]);
    if !matches!(scheme.as_str(), "https" | "http" | "wss" | "ws") {
        return None;
    }
    let authority_start = split + 3;
    let authority_end = value[authority_start..].find(['/', '?', '#']).map_or(value.len(), |i| authority_start + i);
    let authority = &value[authority_start..authority_end];
    let (host_part, port) = if authority.contains(':') {
        endpoint(authority)?
    } else {
        let h = lower(authority);
        if !host(&h) {
            return None;
        }
        (h, String::new())
    };
    Some(Url { scheme, host: host_part, port, authority_start, authority_end })
}

/// Whether `host` is `domain` or a subdomain of it (`notexample.com` isn't in `example.com`).
/// An empty domain covers nothing.
pub fn in_domain(host: &str, domain: &str) -> bool {
    !domain.is_empty()
        && (host == domain
            || (host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.'))
}

/// The patch's connection settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Network {
    /// Replaces the client's discovery host `ns.rec.net`: a bare `host[:port]` (the request keeps
    /// its scheme) or a full `http(s)://host[:port]` origin. Empty leaves discovery unchanged.
    pub api_host: String,
    /// The service domain: certificate and cached-address fixes apply to it and its subdomains.
    pub server_domain: String,
    /// A previous service domain whose cached addresses are moved to `server_domain`.
    pub cached_server_domain: String,
    pub disable_certificate_pinning: bool,
    pub allow_unsigned_images: bool,
}

impl Network {
    /// Whether `api_host` is a full origin rather than a bare host.
    pub fn api_origin(&self) -> bool {
        self.api_host.contains("://")
    }

    /// Whether the supplied values are usable: `api_host` a host or http(s) origin with nothing
    /// after the authority, `server_domain` a host covering it, `cached_server_domain` a host.
    pub fn valid(&self) -> bool {
        let origin = if self.api_origin() { self.api_host.clone() } else { format!("https://{}", self.api_host) };
        let mut api = Url::default();
        if !self.api_host.is_empty() {
            match parse_url(&origin) {
                Some(url) if (url.scheme == "https" || url.scheme == "http") && url.authority_end == origin.len() => api = url,
                _ => return false,
            }
        }
        (self.server_domain.is_empty() || host(&self.server_domain))
            && (self.api_host.is_empty() || self.server_domain.is_empty() || in_domain(&api.host, &self.server_domain))
            && (self.cached_server_domain.is_empty() || host(&self.cached_server_domain))
    }

    /// Rewrites `value` in place: the discovery host `ns.rec.net` becomes `api_host`, and an address
    /// under `cached_server_domain` moves to `server_domain` keeping its service prefix and port.
    /// Returns whether anything changed.
    pub fn rewrite(&self, value: &mut String) -> bool {
        let Some(url) = parse_url(value) else { return false };
        if !self.api_host.is_empty() && url.host == "ns.rec.net" && (url.scheme == "https" || url.scheme == "http") {
            if self.api_origin() {
                value.replace_range(..url.authority_end, &self.api_host);
            } else {
                value.replace_range(url.authority_start..url.authority_end, &self.api_host);
            }
            return true;
        }
        // Current hosts win when the old domain is a parent of the new one, so a fresh address is
        // never migrated twice.
        if in_domain(&url.host, &self.server_domain) {
            return false;
        }
        if !self.server_domain.is_empty()
            && !self.cached_server_domain.is_empty()
            && self.cached_server_domain != self.server_domain
            && in_domain(&url.host, &self.cached_server_domain)
        {
            let prefix = &url.host[..url.host.len() - self.cached_server_domain.len()];
            let port = if url.port.is_empty() { String::new() } else { format!(":{}", url.port) };
            value.replace_range(url.authority_start..url.authority_end, &format!("{prefix}{}{port}", self.server_domain));
            return true;
        }
        false
    }

    /// Whether `value` is an address in the service domain.
    pub fn owns(&self, value: &str) -> bool {
        parse_url(value).is_some_and(|url| in_domain(&url.host, &self.server_domain))
    }
}

/// Whether `xml` is a .NET RSA **public** key: `<RSAKeyValue>` holding exactly one `<Modulus>` and
/// one `<Exponent>` of Base64, in either order, and nothing else. Private fields, attributes,
/// entities and nesting are all refused. At most 4096 bytes.
pub fn public_key(xml: &str) -> bool {
    if xml.len() > 4096 {
        return false;
    }
    let bytes = xml.as_bytes();
    let mut cursor = 0;
    let skip_space = |cursor: &mut usize| {
        while *cursor < bytes.len() && bytes[*cursor].is_ascii_whitespace() {
            *cursor += 1;
        }
    };
    let consume = |cursor: &mut usize, token: &str| {
        skip_space(cursor);
        if xml[*cursor..].starts_with(token) {
            *cursor += token.len();
            true
        } else {
            false
        }
    };
    if !consume(&mut cursor, "<RSAKeyValue>") {
        return false;
    }
    let (mut modulus, mut exponent) = (false, false);
    for _ in 0..2 {
        skip_space(&mut cursor);
        let rest = &xml[cursor..];
        let field = if rest.starts_with("<Modulus>") && !modulus {
            modulus = true;
            "Modulus"
        } else if rest.starts_with("<Exponent>") && !exponent {
            exponent = true;
            "Exponent"
        } else {
            return false;
        };
        cursor += field.len() + 2;
        let close = format!("</{field}>");
        let Some(end) = xml[cursor..].find(&close).map(|i| cursor + i) else { return false };
        let content: String = xml[cursor..end].chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if !base64(&content) {
            return false;
        }
        cursor = end + close.len();
    }
    if !consume(&mut cursor, "</RSAKeyValue>") {
        return false;
    }
    skip_space(&mut cursor);
    modulus && exponent && cursor == xml.len()
}

/// Non-empty standard Base64 with correct padding.
fn base64(content: &str) -> bool {
    if content.is_empty() || content.len() % 4 != 0 || !content.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=') {
        return false;
    }
    match content.find('=') {
        None => true,
        Some(padding) => padding >= content.len() - 2 && content[padding..].bytes().all(|c| c == b'='),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(api: &str, domain: &str, cached: &str) -> Network {
        Network { api_host: api.into(), server_domain: domain.into(), cached_server_domain: cached.into(), ..Default::default() }
    }

    #[test]
    fn host_names() {
        for good in ["rektroom.dev", "ns.rektroom.dev", "a-b.c1", "localhost"] {
            assert!(host(good), "{good}");
        }
        for bad in ["", "rektroom.dev.", "-a.dev", "a-.dev", "a..dev", "A.dev", "a_b.dev", "user@a.dev", "[::1]", &"a".repeat(64)] {
            assert!(!host(bad), "{bad}");
        }
        assert_eq!(endpoint("Local.Host:8080"), Some(("local.host".into(), "8080".into())));
        for bad in ["a.dev:", "a.dev:0", "a.dev:65536", "a.dev:123456", "a.dev:8o"] {
            assert_eq!(endpoint(bad), None, "{bad}");
        }
    }

    #[test]
    fn urls() {
        let u = parse_url("HTTPS://NS.Rec.Net:443/api/x?y#z").unwrap();
        assert_eq!((u.scheme.as_str(), u.host.as_str(), u.port.as_str(), u.authority_start, u.authority_end), ("https", "ns.rec.net", "443", 8, 22));
        assert_eq!(parse_url("wss://a.dev").unwrap().authority_end, 11);
        for bad in ["ftp://a.dev", "a.dev/x", "https://u:p@a.dev/", "https://[::1]/", "https:///x"] {
            assert_eq!(parse_url(bad), None, "{bad}");
        }
        assert!(in_domain("rektroom.dev", "rektroom.dev") && in_domain("api.rektroom.dev", "rektroom.dev"));
        assert!(!in_domain("notrektroom.dev", "rektroom.dev") && !in_domain("rektroom.dev", "") && !in_domain("dev", "rektroom.dev"));
    }

    #[test]
    fn validity() {
        assert!(net("", "", "").valid());
        assert!(net("https://ns.rektroom.dev", "rektroom.dev", "").valid());
        assert!(net("ns.rektroom.dev", "rektroom.dev", "old.example").valid());
        assert!(net("http://localhost:8080", "", "").valid());
        assert!(!net("https://ns.rektroom.dev/", "rektroom.dev", "").valid(), "no trailing slash");
        assert!(!net("wss://ns.rektroom.dev", "", "").valid(), "http(s) only");
        assert!(!net("ns.other.dev", "rektroom.dev", "").valid(), "domain must cover the api host");
        assert!(!net("", "rektroom.dev.", "").valid() && !net("", "", "bad_domain").valid());
    }

    #[test]
    fn rewrites() {
        let n = net("https://ns.rektroom.dev", "rektroom.dev", "old.example");
        let mut v = "https://ns.rec.net/api/config?x=1".to_owned();
        assert!(n.rewrite(&mut v));
        assert_eq!(v, "https://ns.rektroom.dev/api/config?x=1");
        let mut v = "http://ns.rec.net:80/".to_owned();
        assert!(n.rewrite(&mut v));
        assert_eq!(v, "https://ns.rektroom.dev/", "a full origin replaces the scheme too");

        let bare = net("ns.rektroom.dev:8443", "rektroom.dev", "");
        let mut v = "http://ns.rec.net/x".to_owned();
        assert!(bare.rewrite(&mut v));
        assert_eq!(v, "http://ns.rektroom.dev:8443/x", "a bare host keeps the request's scheme");
        let mut v = "wss://ns.rec.net/x".to_owned();
        assert!(!bare.rewrite(&mut v), "only http(s) discovery is rewritten");

        let mut v = "https://api.old.example:444/p?q".to_owned();
        assert!(n.rewrite(&mut v));
        assert_eq!(v, "https://api.rektroom.dev:444/p?q");
        for untouched in ["https://api.rektroom.dev/x", "https://img.rec.net/x", "https://notold.example/x", "not a url"] {
            let mut v = untouched.to_owned();
            assert!(!n.rewrite(&mut v), "{untouched}");
            assert_eq!(v, untouched);
        }
        // An old domain that is a parent of the new one never migrates a current address twice.
        let parent = net("", "new.example", "example");
        let mut v = "https://api.new.example/x".to_owned();
        assert!(!parent.rewrite(&mut v));
        assert!(n.owns("https://img.rektroom.dev/x") && !n.owns("https://img.rec.net/x"));
    }

    #[test]
    fn public_keys() {
        assert!(public_key("<RSAKeyValue><Modulus>dGVzdA==</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>"));
        assert!(public_key(" <RSAKeyValue>\n <Exponent>AQAB</Exponent>\n <Modulus>dGVz dA==</Modulus>\n</RSAKeyValue> "));
        for bad in [
            "",
            "<RSAKeyValue><Modulus>dGVzdA==</Modulus></RSAKeyValue>",
            "<RSAKeyValue><Modulus>dGVzdA==</Modulus><Modulus>dGVzdA==</Modulus></RSAKeyValue>",
            "<RSAKeyValue><Modulus>dGVzdA==</Modulus><Exponent>AQAB</Exponent><D>AQAB</D></RSAKeyValue>",
            "<RSAKeyValue><Modulus>dGVzdA=</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>",
            "<RSAKeyValue><Modulus>dG=VzdA=</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>",
            "<RSAKeyValue><Modulus></Modulus><Exponent>AQAB</Exponent></RSAKeyValue>",
            "<RSAKeyValue a='1'><Modulus>dGVzdA==</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>",
            "<RSAKeyValue><Modulus>dGVzdA==</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>x",
        ] {
            assert!(!public_key(bad), "{bad}");
        }
        let long = format!("<RSAKeyValue><Modulus>{}</Modulus><Exponent>AQAB</Exponent></RSAKeyValue>", "A".repeat(4096));
        assert!(!public_key(&long));
    }
}
