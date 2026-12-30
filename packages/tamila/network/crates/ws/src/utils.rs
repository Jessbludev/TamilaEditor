use crate::{Result, WsError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsUrl {
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// Parsea `ws://host[:port][/path][?q]`. `wss://` se rechaza explícitamente (sin TLS en este crate).
pub fn parse_ws_url(url: &str) -> Result<WsUrl> {
    let bad = || WsError::BadUrl(url.to_string());
    if url.starts_with("wss://") { return Err(WsError::BadUrl(format!("{url}: wss no soportado (usar proxy TLS)"))); }
    let rest = url.strip_prefix("ws://").ok_or_else(bad)?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], if rest.as_bytes()[i] == b'/' { rest[i..].to_string() } else { format!("/{}", &rest[i..]) }),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() || authority.contains('@') { return Err(bad()); }
    let (host, port) = if let Some(h) = authority.strip_prefix('[') {
        // IPv6: [::1]:8080
        let (h, after) = h.split_once(']').ok_or_else(bad)?;
        (h.to_string(), after.strip_prefix(':').map(|p| p.parse().map_err(|_| bad())).transpose()?.unwrap_or(80))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
            None => (authority.to_string(), 80),
        }
    };
    if host.is_empty() { return Err(bad()); }
    Ok(WsUrl { host, port, path })
}

/// Comprueba el header `Origin` contra una lista permitida (`None` = sin header, p. ej. clientes nativos).
pub fn origin_allowed(origin: Option<&str>, allowed: &[String]) -> bool {
    match origin {
        None => true,
        Some(o) => allowed.iter().any(|a| a == "*" || a.eq_ignore_ascii_case(o)),
    }
}

/// Elige el primer subprotocolo del cliente que el servidor soporte.
pub fn pick_protocol<'a>(offered: &'a str, supported: &[String]) -> Option<&'a str> {
    offered.split(',').map(str::trim).find(|p| supported.iter().any(|s| s == p))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        let u = parse_ws_url("ws://localhost:9001/editor?x=1").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("localhost", 9001, "/editor?x=1"));
        assert_eq!(parse_ws_url("ws://example.com").unwrap(), WsUrl { host: "example.com".into(), port: 80, path: "/".into() });
        assert_eq!(parse_ws_url("ws://[::1]:8080/a").unwrap().host, "::1");
        assert_eq!(parse_ws_url("ws://h?q").unwrap().path, "/?q");
        for bad in ["http://x", "ws://", "ws://:80", "ws://u@h", "ws://h:notaport", "wss://h"] {
            assert!(parse_ws_url(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn origin_and_protocol() {
        let allowed = vec!["http://localhost:3000".to_string()];
        assert!(origin_allowed(None, &allowed));
        assert!(origin_allowed(Some("HTTP://LOCALHOST:3000"), &allowed));
        assert!(!origin_allowed(Some("http://evil.example"), &allowed));
        assert!(origin_allowed(Some("anything"), &["*".to_string()]));
        let sup = vec!["mqtt".to_string(), "tamila.v1".to_string()];
        assert_eq!(pick_protocol("foo, tamila.v1, mqtt", &sup), Some("tamila.v1"));
        assert_eq!(pick_protocol("foo", &sup), None);
    }
}
