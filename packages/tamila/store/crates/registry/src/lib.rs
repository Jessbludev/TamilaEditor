//! Registro del store.
//!
//! - [`Index`]: catálogo de releases. Cada entrada guarda el release firmado completo; al cargar un
//!   índice de una fuente no confiable TODAS las firmas se re-verifican y se exige continuidad de
//!   firmante por paquete (una clave distinta no puede publicar nuevas versiones de un id existente).
//! - [`resolve`]: resolución semver con backtracking.
//! - [`local`]: `LocalStore` (índice + instalados), `Source`/`DirSource` e instalación verificada.
pub mod local;
pub mod resolve;

pub use local::{DirSource, LocalStore, Source, SyncStats};
pub use resolve::{resolve, Requirement, Resolved, ResolveError};

use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tamila_b3::Hash;
use tamila_manifest::{Manifest, ManifestError, SignedRelease};
use tamila_sign::PublicKey;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("manifiesto: {0}")]
    Manifest(#[from] ManifestError),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("cache: {0}")]
    Cache(#[from] tamila_cache::CacheError),
    #[error("{id} {version} ya está publicado")]
    DuplicateVersion { id: String, version: Version },
    #[error("{id}: el firmante {got} no coincide con el del paquete existente {expected}")]
    SignerChanged { id: String, expected: String, got: String },
    #[error("entrada de índice inconsistente: {0}")]
    BadEntry(String),
    #[error("release {id} {version} mutado en la fuente (mismo id/versión, distinto hash)")]
    Mutated { id: String, version: Version },
    #[error("el paquete descargado no coincide con el hash firmado: {0}")]
    PackageMismatch(String),
    #[error("resolución: {0}")]
    Resolve(#[from] ResolveError),
    #[error("{0} no está instalado")]
    NotInstalled(String),
    #[error("{id} es requerido por {by}")]
    InUse { id: String, by: String },
    #[error("fuente: {0}")]
    Source(String),
}
pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseEntry {
    pub version: Version,
    pub package_hash: Hash,
    pub size: u64,
    /// `SignedRelease::encode()`: es la fuente de verdad; los demás campos se validan contra ella.
    pub release: String,
    #[serde(default)]
    pub yanked: bool,
}

impl ReleaseEntry {
    pub fn signed(&self) -> Result<SignedRelease> { Ok(SignedRelease::decode(&self.release)?) }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub packages: BTreeMap<String, Vec<ReleaseEntry>>,
}

impl Index {
    pub fn new() -> Self { Self::default() }

    /// Publica un release (verifica firma y manifiesto, versión única y continuidad de firmante).
    pub fn add_release(&mut self, r: &SignedRelease, size: u64, trusted: &[PublicKey]) -> Result<Manifest> {
        let m = r.verify(trusted)?;
        let list = self.packages.entry(m.id.clone()).or_default();
        if list.iter().any(|e| e.version == m.version) { return Err(StoreError::DuplicateVersion { id: m.id, version: m.version }); }
        if let Some(first) = list.first() {
            let expected = first.signed()?.signer;
            if expected != r.signer { return Err(StoreError::SignerChanged { id: m.id, expected: expected.to_hex(), got: r.signer.to_hex() }); }
        }
        list.push(ReleaseEntry { version: m.version.clone(), package_hash: r.package_hash, size, release: r.encode(), yanked: false });
        list.sort_by(|a, b| a.version.cmp(&b.version));
        Ok(m)
    }

    pub fn releases(&self, id: &str) -> &[ReleaseEntry] { self.packages.get(id).map_or(&[], Vec::as_slice) }
    pub fn get(&self, id: &str, v: &Version) -> Option<&ReleaseEntry> { self.releases(id).iter().find(|e| e.version == *v) }

    /// Retira una versión de la resolución (no se borra: quien ya la tiene instalada la conserva).
    pub fn yank(&mut self, id: &str, v: &Version) -> bool {
        self.packages.get_mut(id).and_then(|l| l.iter_mut().find(|e| e.version == *v)).map(|e| e.yanked = true).is_some()
    }

    /// Parsea un índice recibido de una fuente externa y lo valida entero.
    pub fn from_json(text: &str, trusted: &[PublicKey]) -> Result<Self> {
        let idx: Index = serde_json::from_str(text)?;
        idx.validate(trusted)?;
        Ok(idx)
    }
    pub fn to_json(&self) -> String { serde_json::to_string_pretty(self).expect("el índice siempre serializa") }

    pub fn validate(&self, trusted: &[PublicKey]) -> Result<()> {
        for (id, list) in &self.packages {
            let mut signer: Option<PublicKey> = None;
            for (i, e) in list.iter().enumerate() {
                let r = e.signed()?;
                let m = r.verify(trusted)?;
                let bad = |why: &str| Err(StoreError::BadEntry(format!("{id} {}: {why}", e.version)));
                if m.id != *id { return bad("el id del manifiesto no coincide con la clave del índice"); }
                if m.version != e.version { return bad("la versión del manifiesto no coincide"); }
                if r.package_hash != e.package_hash { return bad("package_hash distinto del firmado"); }
                if i > 0 && list[i - 1].version >= e.version { return bad("versiones duplicadas o desordenadas"); }
                match signer { None => signer = Some(r.signer), Some(s) if s != r.signer => return bad("cambio de firmante dentro del paquete"), _ => {} }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use tamila_sign::SigningKey;

    pub fn manifest(id: &str, version: &str, deps: &[(&str, &str)]) -> String {
        let mut s = format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"{version}\"\nkind = \"plugin\"\nentry = \"p.wasm\"\n");
        if !deps.is_empty() {
            s.push_str("[dependencies]\n");
            for (d, r) in deps { s.push_str(&format!("\"{d}\" = \"{r}\"\n")); }
        }
        s
    }
    pub fn release(sk: &SigningKey, id: &str, version: &str, deps: &[(&str, &str)], pkg: &[u8]) -> SignedRelease {
        SignedRelease::sign(&manifest(id, version, deps), tamila_b3::hash(pkg), sk).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;
    use tamila_sign::SigningKey;

    #[test]
    fn publish_rules() {
        let (a, b) = (SigningKey::from_seed([1; 32]), SigningKey::from_seed([2; 32]));
        let mut idx = Index::new();
        idx.add_release(&release(&a, "acme.x", "1.0.0", &[], b"1"), 1, &[]).unwrap();
        idx.add_release(&release(&a, "acme.x", "0.9.0", &[], b"0"), 1, &[]).unwrap();
        assert_eq!(idx.releases("acme.x").iter().map(|e| e.version.to_string()).collect::<Vec<_>>(), ["0.9.0", "1.0.0"], "ordenado por versión");
        assert!(matches!(idx.add_release(&release(&a, "acme.x", "1.0.0", &[], b"other"), 1, &[]), Err(StoreError::DuplicateVersion { .. })));
        assert!(matches!(idx.add_release(&release(&b, "acme.x", "2.0.0", &[], b"2"), 1, &[]), Err(StoreError::SignerChanged { .. })), "otra clave no puede publicar sobre un id existente");
        assert!(idx.add_release(&release(&b, "acme.y", "1.0.0", &[], b"y"), 1, &[a.public()]).is_err(), "firmante fuera de la lista de confianza");
        assert!(idx.yank("acme.x", &Version::new(1, 0, 0)) && !idx.yank("acme.x", &Version::new(7, 0, 0)));
    }

    #[test]
    fn untrusted_index_is_fully_revalidated() {
        let a = SigningKey::from_seed([1; 32]);
        let mut idx = Index::new();
        idx.add_release(&release(&a, "acme.x", "1.0.0", &[], b"1"), 1, &[]).unwrap();
        idx.add_release(&release(&a, "acme.z", "1.0.0", &[], b"z"), 1, &[]).unwrap();
        let json = idx.to_json();
        assert_eq!(Index::from_json(&json, &[a.public()]).unwrap(), idx);

        // 1) hash del campo manipulado (la firma cubre el hash real)
        let mut t = idx.clone();
        t.packages.get_mut("acme.x").unwrap()[0].package_hash = tamila_b3::hash(b"evil");
        assert!(Index::from_json(&t.to_json(), &[]).is_err());
        // 2) release de otro paquete colgado bajo otra clave
        let mut t = idx.clone();
        let z = t.packages["acme.z"].clone();
        t.packages.insert("acme.y".into(), z);
        assert!(Index::from_json(&t.to_json(), &[]).is_err());
        // 3) firma alterada
        let t = json.replacen("signature: ", "signature: 00", 1);
        assert!(Index::from_json(&t, &[]).is_err());
        // 4) firmante no confiable
        assert!(Index::from_json(&json, &[SigningKey::from_seed([9; 32]).public()]).is_err());
        assert!(Index::from_json("{no json", &[]).is_err());
    }
}
