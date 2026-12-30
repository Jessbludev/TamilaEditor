use crate::{resolve, Index, Requirement, Resolved, Result, StoreError};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, HashSet}, fs, io::Write, path::{Path, PathBuf}};
use tamila_b3::{hash, Hash};
use tamila_cache::{GcStats, ObjectStore};
use tamila_manifest::{Manifest, SignedRelease};
use tamila_sign::PublicKey;

/// Origen de índice y paquetes (directorio local, HTTP, …). Nada de lo que devuelva se da por bueno sin verificar.
pub trait Source {
    fn fetch_index(&self) -> Result<String>;
    fn fetch_package(&self, hash: &Hash) -> Result<Vec<u8>>;
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut f = fs::File::create(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    fs::rename(&tmp, path).inspect_err(|_| { let _ = fs::remove_file(&tmp); })
}

/// Fuente respaldada por un directorio: `index.json` + `packages/<hash>.tpk`. También sirve como
/// herramienta de publicación (`publish`).
pub struct DirSource { root: PathBuf }

impl DirSource {
    pub fn new(root: impl Into<PathBuf>) -> Self { Self { root: root.into() } }
    fn pkg_path(&self, h: &Hash) -> PathBuf { self.root.join("packages").join(format!("{}.tpk", h.to_hex())) }

    pub fn publish(&self, release: &SignedRelease, package: &[u8], trusted: &[PublicKey]) -> Result<Manifest> {
        if hash(package) != release.package_hash { return Err(StoreError::PackageMismatch("el paquete no coincide con el hash firmado".into())); }
        fs::create_dir_all(self.root.join("packages"))?;
        let mut index = match fs::read_to_string(self.root.join("index.json")) {
            Ok(t) => Index::from_json(&t, trusted)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Index::new(),
            Err(e) => return Err(e.into()),
        };
        let m = index.add_release(release, package.len() as u64, trusted)?;
        write_atomic(&self.pkg_path(&release.package_hash), package)?; // primero el blob, luego el índice que lo referencia
        write_atomic(&self.root.join("index.json"), index.to_json().as_bytes())?;
        Ok(m)
    }
}

impl Source for DirSource {
    fn fetch_index(&self) -> Result<String> { fs::read_to_string(self.root.join("index.json")).map_err(|e| StoreError::Source(format!("index.json: {e}"))) }
    fn fetch_package(&self, h: &Hash) -> Result<Vec<u8>> { fs::read(self.pkg_path(h)).map_err(|e| StoreError::Source(format!("paquete {}: {e}", h.short()))) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed { pub version: Version, pub package_hash: Hash }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncStats { pub added: usize, pub yanked: usize }

/// Estado local: copia del índice (ya verificado) y paquetes instalados.
pub struct LocalStore {
    dir: PathBuf,
    index: Index,
    installed: BTreeMap<String, Installed>,
    trusted: Vec<PublicKey>,
}

impl LocalStore {
    /// `trusted`: claves de firmantes aceptados (vacío = cualquiera con firma válida).
    pub fn open(dir: impl Into<PathBuf>, trusted: Vec<PublicKey>) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        let index = match fs::read_to_string(dir.join("index.json")) { Ok(t) => Index::from_json(&t, &trusted)?, Err(e) if e.kind() == std::io::ErrorKind::NotFound => Index::new(), Err(e) => return Err(e.into()) };
        let installed = match fs::read_to_string(dir.join("installed.json")) { Ok(t) => serde_json::from_str(&t)?, Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(), Err(e) => return Err(e.into()) };
        Ok(Self { dir, index, installed, trusted })
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(&self.dir.join("index.json"), self.index.to_json().as_bytes())?;
        write_atomic(&self.dir.join("installed.json"), &serde_json::to_vec_pretty(&self.installed)?)?;
        Ok(())
    }

    pub fn index(&self) -> &Index { &self.index }
    pub fn installed(&self) -> &BTreeMap<String, Installed> { &self.installed }
    pub fn installed_manifest(&self, id: &str) -> Result<Manifest> {
        let i = self.installed.get(id).ok_or_else(|| StoreError::NotInstalled(id.into()))?;
        let e = self.index.get(id, &i.version).ok_or_else(|| StoreError::BadEntry(format!("{id} {} instalado pero ausente del índice", i.version)))?;
        Ok(e.signed()?.verify(&self.trusted)?)
    }

    /// Incorpora releases nuevos de la fuente. Detecta releases mutados y cambios de firmante.
    pub fn sync(&mut self, src: &dyn Source) -> Result<SyncStats> {
        let remote = Index::from_json(&src.fetch_index()?, &self.trusted)?;
        let mut st = SyncStats::default();
        for (id, list) in &remote.packages {
            for e in list {
                match self.index.get(id, &e.version) {
                    None => { self.index.add_release(&e.signed()?, e.size, &self.trusted)?; st.added += 1; }
                    Some(l) if l.package_hash != e.package_hash => return Err(StoreError::Mutated { id: id.clone(), version: e.version.clone() }),
                    Some(_) => {}
                }
                if e.yanked && self.index.yank(id, &e.version) { st.yanked += 1; }
            }
        }
        self.save()?;
        Ok(st)
    }

    /// Resuelve, descarga lo que falte, verifica hash contra la firma y recién entonces registra
    /// TODO como instalado (si algo falla no queda un estado a medias).
    pub fn install(&mut self, src: &dyn Source, cache: &ObjectStore, roots: &[Requirement], editor: Option<&Version>) -> Result<Vec<Resolved>> {
        let plan = resolve(&self.index, roots, editor)?;
        for r in &plan {
            if cache.contains(&r.package_hash) && cache.get(&r.package_hash).is_ok() { continue; }
            let bytes = src.fetch_package(&r.package_hash)?;
            cache.put_expected(&r.package_hash, &bytes).map_err(|e| match e {
                tamila_cache::CacheError::HashMismatch { .. } => StoreError::PackageMismatch(format!("{} {}", r.id, r.version)),
                e => e.into(),
            })?;
        }
        for r in &plan { self.installed.insert(r.id.clone(), Installed { version: r.version.clone(), package_hash: r.package_hash }); }
        self.save()?;
        Ok(plan)
    }

    pub fn uninstall(&mut self, id: &str, force: bool) -> Result<()> {
        if !self.installed.contains_key(id) { return Err(StoreError::NotInstalled(id.into())); }
        if !force {
            for other in self.installed.keys().filter(|k| *k != id) {
                if self.installed_manifest(other)?.dependencies.contains_key(id) { return Err(StoreError::InUse { id: id.into(), by: other.clone() }); }
            }
        }
        self.installed.remove(id);
        self.save()
    }

    pub fn live_hashes(&self) -> HashSet<Hash> { self.installed.values().map(|i| i.package_hash).collect() }
    /// Borra de la cache todo paquete que no esté instalado.
    pub fn gc(&self, cache: &ObjectStore) -> Result<GcStats> { Ok(cache.gc(&self.live_hashes())?) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::release;
    use std::cell::Cell;
    use tamila_sign::SigningKey;

    struct Counting<'a> { inner: &'a DirSource, fetched: Cell<u32> }
    impl Source for Counting<'_> {
        fn fetch_index(&self) -> Result<String> { self.inner.fetch_index() }
        fn fetch_package(&self, h: &Hash) -> Result<Vec<u8>> { self.fetched.set(self.fetched.get() + 1); self.inner.fetch_package(h) }
    }

    struct Env { _d: tempfile::TempDir, src: DirSource, store: LocalStore, cache: ObjectStore, sk: SigningKey }
    fn env() -> Env {
        let d = tempfile::tempdir().unwrap();
        let sk = SigningKey::from_seed([8; 32]);
        let src = DirSource::new(d.path().join("remote"));
        for (id, v, deps) in [("acme.lib", "1.0.0", vec![]), ("acme.lib", "1.1.0", vec![]), ("acme.app", "1.0.0", vec![("acme.lib", "^1")])] {
            let pkg = format!("paquete {id} {v}").into_bytes();
            src.publish(&release(&sk, id, v, &deps, &pkg), &pkg, &[]).unwrap();
        }
        let store = LocalStore::open(d.path().join("local"), vec![sk.public()]).unwrap();
        let cache = ObjectStore::open(d.path().join("cache")).unwrap();
        Env { _d: d, src, store, cache, sk }
    }
    fn app() -> Vec<Requirement> { vec![Requirement::new("acme.app", "*").unwrap()] }

    #[test]
    fn sync_install_persist_and_skip_cached() {
        let mut e = env();
        assert_eq!(e.store.sync(&e.src).unwrap(), SyncStats { added: 3, yanked: 0 });
        assert_eq!(e.store.sync(&e.src).unwrap(), SyncStats::default(), "idempotente");
        let counting = Counting { inner: &e.src, fetched: Cell::new(0) };
        let plan = e.store.install(&counting, &e.cache, &app(), None).unwrap();
        assert_eq!(plan.iter().map(|r| format!("{}@{}", r.id, r.version)).collect::<Vec<_>>(), ["acme.lib@1.1.0", "acme.app@1.0.0"]);
        assert_eq!(counting.fetched.get(), 2);
        for r in &plan { assert_eq!(hash(&e.cache.get(&r.package_hash).unwrap()), r.package_hash); }
        // persistencia
        let reopened = LocalStore::open(e._d.path().join("local"), vec![e.sk.public()]).unwrap();
        assert_eq!(reopened.installed().len(), 2);
        assert_eq!(reopened.installed_manifest("acme.app").unwrap().dependencies.len(), 1);
        // segunda instalación: todo está en cache, no se descarga nada
        e.store.install(&counting, &e.cache, &app(), None).unwrap();
        assert_eq!(counting.fetched.get(), 2);
    }

    #[test]
    fn tampered_package_aborts_without_partial_state() {
        let mut e = env();
        e.store.sync(&e.src).unwrap();
        let app_hash = e.store.index().get("acme.app", &Version::new(1, 0, 0)).unwrap().package_hash;
        fs::write(e.src.pkg_path(&app_hash), b"malware").unwrap(); // el servidor sirve otra cosa
        let err = e.store.install(&e.src, &e.cache, &app(), None).unwrap_err();
        assert!(matches!(err, StoreError::PackageMismatch(_)), "{err}");
        assert!(e.store.installed().is_empty(), "no se registra nada si falla la verificación");
        assert!(!e.cache.contains(&app_hash));
    }

    #[test]
    fn uninstall_gc_and_yank_via_sync() {
        let mut e = env();
        e.store.sync(&e.src).unwrap();
        e.store.install(&e.src, &e.cache, &app(), None).unwrap();
        assert!(matches!(e.store.uninstall("acme.lib", false), Err(StoreError::InUse { .. })));
        assert!(matches!(e.store.uninstall("acme.zzz", false), Err(StoreError::NotInstalled(_))));
        e.store.uninstall("acme.app", false).unwrap();
        e.store.uninstall("acme.lib", false).unwrap();
        let st = e.store.gc(&e.cache).unwrap();
        assert_eq!((st.removed, st.kept), (2, 0));
        // yank remoto: se refleja en sync y deja de resolverse
        let mut remote = Index::from_json(&e.src.fetch_index().unwrap(), &[]).unwrap();
        remote.yank("acme.lib", &Version::new(1, 1, 0));
        fs::write(e._d.path().join("remote/index.json"), remote.to_json()).unwrap();
        assert_eq!(e.store.sync(&e.src).unwrap().yanked, 1);
        let plan = e.store.install(&e.src, &e.cache, &app(), None).unwrap();
        assert_eq!(plan[0].version, Version::new(1, 0, 0), "1.1.0 retirada → cae a 1.0.0");
    }

    #[test]
    fn hostile_sources_are_rejected() {
        let mut e = env();
        e.store.sync(&e.src).unwrap();
        // release mutado: mismo id/versión, otro paquete, misma clave válida
        let mut remote = Index::from_json(&e.src.fetch_index().unwrap(), &[]).unwrap();
        remote.packages.get_mut("acme.lib").unwrap().retain(|x| x.version != Version::new(1, 0, 0));
        let r = release(&e.sk, "acme.lib", "1.0.0", &[], b"otro contenido");
        remote.add_release(&r, 1, &[]).unwrap();
        fs::write(e._d.path().join("remote/index.json"), remote.to_json()).unwrap();
        assert!(matches!(e.store.sync(&e.src), Err(StoreError::Mutated { .. })));
        // firmante no confiable: la clave del atacante no está en `trusted`
        let evil = SigningKey::from_seed([66; 32]);
        let d2 = tempfile::tempdir().unwrap();
        let src2 = DirSource::new(d2.path());
        src2.publish(&release(&evil, "evil.pkg", "1.0.0", &[], b"x"), b"x", &[]).unwrap();
        assert!(e.store.sync(&src2).is_err());
        assert!(e.store.index().packages.get("evil.pkg").is_none());
        // publicar con un paquete que no coincide con la firma
        assert!(matches!(src2.publish(&release(&evil, "evil.two", "1.0.0", &[], b"a"), b"b", &[]), Err(StoreError::PackageMismatch(_))));
    }
}
