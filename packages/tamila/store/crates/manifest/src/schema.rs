use crate::{invalid, ManifestError, Result};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Plugin, Mcp, Tool }

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Directorios (relativos al proyecto) legibles.
    #[serde(default)] pub fs_read: Vec<String>,
    #[serde(default)] pub fs_write: Vec<String>,
    /// Hosts de red permitidos: `api.example.com` o `*.example.com`.
    #[serde(default)] pub net_hosts: Vec<String>,
    /// APIs del editor que el plugin puede invocar (`scene.query`, …).
    #[serde(default)] pub editor_api: Vec<String>,
    /// ¿Puede lanzar procesos?
    #[serde(default)] pub spawn: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum McpTransport {
    Stdio { command: String, #[serde(default)] args: Vec<String> },
    Ws { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpSpec { pub transport: McpTransport }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub kind: Kind,
    pub entry: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub authors: Vec<String>,
    #[serde(default)] pub license: Option<String>,
    #[serde(default)] pub editor_req: Option<VersionReq>,
    #[serde(default)] pub dependencies: BTreeMap<String, VersionReq>,
    #[serde(default)] pub capabilities: Capabilities,
    #[serde(default)] pub mcp: Option<McpSpec>,
}

const MAX_LIST: usize = 64;

/// `vendor.name[.sub]`: 2–4 segmentos `[a-z0-9][a-z0-9_-]*`, máx. 128 caracteres.
pub fn validate_id(id: &str) -> Result<()> {
    let segs: Vec<&str> = id.split('.').collect();
    let ok_seg = |s: &&str| {
        let b = s.as_bytes();
        !b.is_empty() && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
    };
    if id.len() > 128 || !(2..=4).contains(&segs.len()) || !segs.iter().all(ok_seg) {
        return invalid("id", format!("{id:?}: se esperaba `vendor.nombre` en minúsculas/dígitos/-/_"));
    }
    Ok(())
}

fn rel_dir(field: &'static str, p: &str) -> Result<()> {
    tamila_format::validate_path(p).map_err(|e| ManifestError::Invalid { field, why: e.to_string() })
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > 256 * 1024 { return invalid("manifest", "demasiado grande"); }
        let m: Manifest = toml::from_str(text).map_err(|e| ManifestError::Toml(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }
    pub fn to_toml(&self) -> String { toml::to_string_pretty(self).expect("el manifiesto siempre serializa") }

    pub fn validate(&self) -> Result<()> {
        validate_id(&self.id)?;
        if self.name.trim().is_empty() || self.name.len() > 128 { return invalid("name", "vacío o > 128 caracteres"); }
        if self.description.len() > 4096 { return invalid("description", "> 4096 caracteres"); }
        if self.authors.len() > MAX_LIST { return invalid("authors", "demasiados"); }
        rel_dir("entry", &self.entry)?;
        match (self.kind, &self.mcp) {
            (Kind::Mcp, None) => return invalid("mcp", "kind = \"mcp\" requiere la sección [mcp]"),
            (Kind::Mcp, Some(_)) => {}
            (_, Some(_)) => return invalid("mcp", "la sección [mcp] solo aplica a kind = \"mcp\""),
            _ => {}
        }
        if self.kind == Kind::Plugin && !self.entry.ends_with(".wasm") { return invalid("entry", "un plugin debe apuntar a un .wasm"); }
        if let Some(McpSpec { transport }) = &self.mcp {
            match transport {
                McpTransport::Stdio { command, args } => {
                    if command.trim().is_empty() || command.contains('\0') { return invalid("mcp.transport.command", "vacío o inválido"); }
                    if args.len() > MAX_LIST { return invalid("mcp.transport.args", "demasiados"); }
                }
                McpTransport::Ws { url } => if !url.starts_with("ws://") { return invalid("mcp.transport.url", "debe empezar por ws://"); },
            }
        }
        for dep in self.dependencies.keys() {
            validate_id(dep)?;
            if *dep == self.id { return invalid("dependencies", "un paquete no puede depender de sí mismo"); }
        }
        if self.dependencies.len() > 256 { return invalid("dependencies", "demasiadas"); }
        let c = &self.capabilities;
        for (f, l) in [("capabilities.fs_read", &c.fs_read), ("capabilities.fs_write", &c.fs_write)] {
            if l.len() > MAX_LIST { return invalid("capabilities", format!("{f}: demasiadas entradas")); }
            for p in l { rel_dir(if f.ends_with("read") { "capabilities.fs_read" } else { "capabilities.fs_write" }, p)?; }
        }
        if c.net_hosts.len() > MAX_LIST || c.editor_api.len() > MAX_LIST { return invalid("capabilities", "demasiadas entradas"); }
        for h in &c.net_hosts {
            let host = h.strip_prefix("*.").unwrap_or(h);
            let ok = !host.is_empty() && host.len() <= 253 && host.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
            if !ok { return invalid("capabilities.net_hosts", format!("{h:?} no es un host válido")); }
        }
        for a in &c.editor_api {
            if a.is_empty() || a.len() > 128 || !a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.') {
                return invalid("capabilities.editor_api", format!("{a:?} inválido"));
            }
        }
        Ok(())
    }

    pub fn supports_editor(&self, editor: &Version) -> bool { self.editor_req.as_ref().is_none_or(|r| r.matches(editor)) }
}

impl Capabilities {
    pub fn allows_editor_api(&self, api: &str) -> bool { self.editor_api.iter().any(|a| a == api) }
    pub fn allows_net(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        self.net_hosts.iter().any(|h| match h.strip_prefix("*.") {
            Some(suffix) => host.len() > suffix.len() + 1 && host.ends_with(suffix) && host.as_bytes()[host.len() - suffix.len() - 1] == b'.',
            None => *h == host,
        })
    }
    fn under(list: &[String], path: &str) -> bool {
        list.iter().any(|d| path == d || (path.starts_with(d.as_str()) && path.as_bytes().get(d.len()) == Some(&b'/')))
    }
    /// `path`: ruta relativa normalizada (sin `..`); la comparación es por componentes.
    pub fn allows_fs_read(&self, path: &str) -> bool { tamila_format::validate_path(path).is_ok() && Self::under(&self.fs_read, path) }
    pub fn allows_fs_write(&self, path: &str) -> bool { tamila_format::validate_path(path).is_ok() && Self::under(&self.fs_write, path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "acme.terrain-tools"
name = "Terrain Tools"
version = "1.2.0-beta.1"
kind = "plugin"
entry = "plugin.wasm"
editor_req = ">=0.1, <0.3"
[dependencies]
"acme.noise" = "^2.0"
[capabilities]
fs_read = ["assets"]
fs_write = ["assets/generated"]
net_hosts = ["api.acme.dev", "*.cdn.acme.dev"]
editor_api = ["scene.query"]
"#;

    #[test]
    fn parses_validates_and_roundtrips() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.version, Version::parse("1.2.0-beta.1").unwrap());
        assert_eq!(Manifest::parse(&m.to_toml()).unwrap(), m);
        assert!(m.supports_editor(&Version::new(0, 2, 5)) && !m.supports_editor(&Version::new(0, 3, 0)));
    }

    #[test]
    fn rejects_invalid_manifests() {
        let bad = |from: &str, to: &str| Manifest::parse(&GOOD.replace(from, to)).is_err();
        assert!(bad("acme.terrain-tools", "Acme.Tools"));
        assert!(bad("acme.terrain-tools", "solo"));
        assert!(bad("1.2.0-beta.1", "uno.dos"));
        assert!(bad("plugin.wasm", "../plugin.wasm"));
        assert!(bad("plugin.wasm", "plugin.bin"), "plugin debe ser .wasm");
        assert!(bad("kind = \"plugin\"", "kind = \"mcp\""), "mcp sin sección [mcp]");
        assert!(bad("\"acme.noise\"", "\"acme.terrain-tools\""), "auto-dependencia");
        assert!(bad("fs_read = [\"assets\"]", "fs_read = [\"../etc\"]"));
        assert!(bad("fs_read = [\"assets\"]", "fs_read = [\"/abs\"]"));
        assert!(bad("api.acme.dev", "bad host!"));
        assert!(bad("scene.query", "Scene Query"));
        assert!(bad("[capabilities]", "surprise = 1\n[capabilities]"), "campos desconocidos prohibidos");
        let mcp = |t: &str| format!("id=\"acme.srv\"\nname=\"S\"\nversion=\"1.0.0\"\nkind=\"mcp\"\nentry=\"README.md\"\n[mcp.transport]\n{t}");
        assert!(Manifest::parse(&mcp("type=\"stdio\"\ncommand=\"node\"\nargs=[\"server.js\"]")).is_ok());
        assert!(Manifest::parse(&mcp("type=\"ws\"\nurl=\"ws://127.0.0.1:9000\"")).is_ok());
        assert!(Manifest::parse(&mcp("type=\"ws\"\nurl=\"http://x\"")).is_err());
        assert!(Manifest::parse(&mcp("type=\"stdio\"\ncommand=\"\"")).is_err());
    }

    #[test]
    fn capability_checks() {
        let c = Manifest::parse(GOOD).unwrap().capabilities;
        assert!(c.allows_editor_api("scene.query") && !c.allows_editor_api("scene.delete"));
        assert!(c.allows_net("api.acme.dev") && c.allows_net("x.cdn.acme.dev") && c.allows_net("A.B.CDN.ACME.DEV"));
        assert!(!c.allows_net("cdn.acme.dev") && !c.allows_net("evilcdn.acme.dev") && !c.allows_net("api.acme.dev.evil.com"));
        assert!(c.allows_fs_read("assets") && c.allows_fs_read("assets/tex/a.png"));
        assert!(!c.allows_fs_read("assets2/x") && !c.allows_fs_read("assets/../secrets") && !c.allows_fs_read("src"));
        assert!(c.allows_fs_write("assets/generated/x") && !c.allows_fs_write("assets/other"));
    }
}
