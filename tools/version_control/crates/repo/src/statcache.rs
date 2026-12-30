use std::{collections::HashMap, fs, path::Path};
use tamila_b3::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StatEntry { pub size: u64, pub mtime_ns: u128, pub mode: u32, pub blob: Hash }

/// Caché (ruta → size, mtime, blob) para no re-hashear archivos sin cambios. Regla "racy-clean": una entrada
/// solo es confiable si el mtime del archivo es anterior (>2 s) al momento en que se escribió la caché; así una
/// edición posterior con mismo tamaño y mtime de granularidad gruesa no pasa desapercibida.
#[derive(Debug, Default)]
pub(crate) struct StatCache {
    written_at_ns: u128,
    map: HashMap<String, StatEntry>,
}

const RACY_NS: u128 = 2_000_000_000;
const HEADER: &str = "avcs-statcache 1";

pub(crate) fn now_ns() -> u128 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()) }

impl StatCache {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else { return Self::default() };
        let mut lines = text.lines();
        let Some(h) = lines.next().and_then(|l| l.strip_prefix(HEADER)) else { return Self::default() };
        let Ok(written_at_ns) = h.trim().parse() else { return Self::default() };
        let mut map = HashMap::new();
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            if let [path, size, mtime, mode, blob] = f[..] {
                if let (Ok(size), Ok(mtime_ns), Ok(mode), Ok(blob)) = (size.parse(), mtime.parse(), mode.parse(), Hash::from_hex(blob)) {
                    map.insert(path.to_string(), StatEntry { size, mtime_ns, mode, blob });
                }
            }
        }
        Self { written_at_ns, map }
    }

    pub fn serialize(&mut self) -> String {
        self.written_at_ns = now_ns();
        let mut s = format!("{HEADER} {}\n", self.written_at_ns);
        let mut keys: Vec<_> = self.map.keys().collect();
        keys.sort();
        for k in keys { let e = &self.map[k]; s.push_str(&format!("{k}\t{}\t{}\t{}\t{}\n", e.size, e.mtime_ns, e.mode, e.blob.to_hex())); }
        s
    }

    pub fn lookup(&self, path: &str, size: u64, mtime_ns: u128, mode: u32) -> Option<Hash> {
        let e = self.map.get(path)?;
        (e.size == size && e.mtime_ns == mtime_ns && e.mode == mode && mtime_ns + RACY_NS < self.written_at_ns).then_some(e.blob)
    }

    pub fn insert(&mut self, path: &str, e: StatEntry) { if !path.contains(['\t', '\n']) { self.map.insert(path.to_string(), e); } }
    pub fn blobs(&self) -> Vec<Hash> { self.map.values().map(|e| e.blob).collect() }
    pub fn retain_paths(&mut self, keep: &std::collections::HashSet<&str>) { self.map.retain(|k, _| keep.contains(k.as_str())); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn racy_rule_and_roundtrip() {
        let mut c = StatCache::default();
        let old = now_ns() - 10_000_000_000;
        let e = |mtime_ns| StatEntry { size: 5, mtime_ns, mode: 0o644, blob: tamila_b3::hash(b"x") };
        c.insert("a.bin", e(old));
        c.insert("fresh.bin", e(now_ns()));
        c.insert("tab\tname", e(old));
        let text = c.serialize();
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("sc"), text).unwrap();
        let c2 = StatCache::load(&d.path().join("sc"));
        assert_eq!(c2.lookup("a.bin", 5, old, 0o644), Some(tamila_b3::hash(b"x")));
        assert_eq!(c2.lookup("a.bin", 6, old, 0o644), None, "tamaño distinto");
        assert_eq!(c2.lookup("a.bin", 5, old + 1, 0o644), None, "mtime distinto");
        assert_eq!(c2.lookup("a.bin", 5, old, 0o755), None, "modo distinto");
        assert_eq!(c2.lookup("fresh.bin", 5, e(0).mtime_ns.max(now_ns() - 1), 0o644), None);
        assert!(c2.map.get("tab\tname").is_none(), "rutas con tab no se cachean");
        assert!(StatCache::load(&d.path().join("nope")).map.is_empty());
        fs::write(d.path().join("bad"), "otra cosa\n").unwrap();
        assert!(StatCache::load(&d.path().join("bad")).map.is_empty());
    }
}
