//! Rutas virtuales: siempre absolutas, separador `/`, normalizadas, sin escapar de la raíz.
use crate::fs::FsError;
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VPath(String);

impl VPath {
    pub fn root() -> Self { VPath("/".into()) }

    /// Acepta `a/b`, `/a/./b//c/`, `/a/b/../c`. Un `..` que sale de la raíz es error.
    pub fn parse(s: &str) -> Result<Self, FsError> {
        if s.contains('\0') || s.contains('\\') { return Err(FsError::InvalidPath(s.to_string())); }
        let mut parts: Vec<&str> = Vec::new();
        for c in s.split('/') {
            match c {
                "" | "." => {}
                ".." => { if parts.pop().is_none() { return Err(FsError::InvalidPath(s.to_string())); } }
                c => parts.push(c),
            }
        }
        Ok(if parts.is_empty() { Self::root() } else { VPath(format!("/{}", parts.join("/"))) })
    }

    pub fn as_str(&self) -> &str { &self.0 }
    pub fn is_root(&self) -> bool { self.0 == "/" }
    pub fn join(&self, rel: &str) -> Result<VPath, FsError> {
        if rel.starts_with('/') { return Err(FsError::InvalidPath(rel.to_string())); }
        VPath::parse(&format!("{}/{}", self.0, rel))
    }
    pub fn components(&self) -> impl Iterator<Item = &str> { self.0.split('/').filter(|c| !c.is_empty()) }
    pub fn file_name(&self) -> Option<&str> { self.components().last() }
    pub fn extension(&self) -> Option<&str> {
        let n = self.file_name()?;
        let i = n.rfind('.')?;
        (i > 0 && i + 1 < n.len()).then(|| &n[i + 1..])
    }
    pub fn parent(&self) -> Option<VPath> {
        if self.is_root() { return None; }
        let i = self.0.rfind('/').unwrap();
        Some(if i == 0 { Self::root() } else { VPath(self.0[..i].to_string()) })
    }
    /// Comparación por componentes (`/ab` no empieza por `/a`).
    pub fn starts_with(&self, base: &VPath) -> bool {
        base.is_root() || self.0 == base.0 || (self.0.starts_with(&base.0) && self.0.as_bytes()[base.0.len()] == b'/')
    }
    pub fn strip_prefix(&self, base: &VPath) -> Option<VPath> {
        if !self.starts_with(base) { return None; }
        if base.is_root() { return Some(self.clone()); }
        let rest = &self.0[base.0.len()..];
        Some(if rest.is_empty() { Self::root() } else { VPath(rest.to_string()) })
    }
    /// Ruta relativa (sin `/` inicial); "" para la raíz.
    pub fn rel(&self) -> &str { self.0.trim_start_matches('/') }
}
impl fmt::Display for VPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
}
impl fmt::Debug for VPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "VPath({})", self.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> VPath { VPath::parse(s).unwrap() }
    #[test]
    fn normalization() {
        assert_eq!(p("a//b/./c/").as_str(), "/a/b/c");
        assert_eq!(p("/a/b/../c").as_str(), "/a/c");
        assert!(p("").is_root() && p("/").is_root() && p("a/..").is_root());
        assert!(VPath::parse("../x").is_err());
        assert!(VPath::parse("/a/../../x").is_err());
        assert!(VPath::parse("a\\b").is_err());
    }
    #[test]
    fn parts() {
        let x = p("/assets/tex/a.b.png");
        assert_eq!(x.file_name(), Some("a.b.png"));
        assert_eq!(x.extension(), Some("png"));
        assert_eq!(x.parent().unwrap().as_str(), "/assets/tex");
        assert_eq!(p("/a").parent().unwrap(), VPath::root());
        assert_eq!(p("/.hidden").extension(), None);
        assert_eq!(VPath::root().join("x/y").unwrap().as_str(), "/x/y");
        assert!(VPath::root().join("/abs").is_err());
    }
    #[test]
    fn prefixes_are_component_wise() {
        assert!(p("/a/b").starts_with(&p("/a")));
        assert!(!p("/ab").starts_with(&p("/a")));
        assert!(p("/a").starts_with(&p("/a")));
        assert_eq!(p("/a/b/c").strip_prefix(&p("/a")).unwrap().as_str(), "/b/c");
        assert!(p("/a").strip_prefix(&p("/a")).unwrap().is_root());
    }
}
