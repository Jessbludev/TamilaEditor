use crate::{Manifest, ManifestError, Result};
use tamila_b3::Hash;
use tamila_sign::{PublicKey, Signature, SigningKey};

pub const RELEASE_CONTEXT: &str = "tamila.release.v1";
const HEADER: &str = "tamila-release v1";

/// Release firmado: manifiesto + hash del paquete (.tpk) + firma sobre ambos.
/// Firmar el hash del paquete liga la identidad del autor al contenido exacto distribuido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedRelease {
    pub manifest_toml: String,
    pub package_hash: Hash,
    pub signer: PublicKey,
    pub signature: Signature,
}

fn signed_bytes(manifest_toml: &str, package_hash: &Hash) -> Vec<u8> {
    let mut v = Vec::with_capacity(manifest_toml.len() + 40);
    v.extend_from_slice(&(manifest_toml.len() as u64).to_le_bytes());
    v.extend_from_slice(manifest_toml.as_bytes());
    v.extend_from_slice(package_hash.as_bytes());
    v
}

impl SignedRelease {
    /// Valida el manifiesto antes de firmarlo (no se firman manifiestos inválidos).
    pub fn sign(manifest_toml: &str, package_hash: Hash, key: &SigningKey) -> Result<Self> {
        Manifest::parse(manifest_toml)?;
        let signature = key.sign(RELEASE_CONTEXT, &signed_bytes(manifest_toml, &package_hash));
        Ok(Self { manifest_toml: manifest_toml.to_string(), package_hash, signer: key.public(), signature })
    }

    /// Comprueba la firma y devuelve el manifiesto. Con `trusted` no vacío, el firmante debe estar en la lista.
    pub fn verify(&self, trusted: &[PublicKey]) -> Result<Manifest> {
        if !trusted.is_empty() && !trusted.contains(&self.signer) { return Err(ManifestError::UntrustedSigner(self.signer.to_hex())); }
        self.signer.verify(RELEASE_CONTEXT, &signed_bytes(&self.manifest_toml, &self.package_hash), &self.signature)?;
        Manifest::parse(&self.manifest_toml)
    }

    /// Formato de texto: cabecera, `signer`, `package`, `signature`, línea `---` y el TOML.
    pub fn encode(&self) -> String {
        format!("{HEADER}\nsigner: {}\npackage: {}\nsignature: {}\n---\n{}", self.signer.to_hex(), self.package_hash.to_hex(), self.signature.to_hex(), self.manifest_toml)
    }

    pub fn decode(s: &str) -> Result<Self> {
        let (head, toml) = s.split_once("\n---\n").ok_or(ManifestError::BadRelease("falta el separador ---"))?;
        let mut lines = head.lines();
        if lines.next() != Some(HEADER) { return Err(ManifestError::BadRelease("cabecera desconocida")); }
        let field = |lines: &mut std::str::Lines<'_>, name: &str| -> Result<String> {
            lines.next().and_then(|l| l.strip_prefix(name)).and_then(|l| l.strip_prefix(": ")).map(str::to_string).ok_or(ManifestError::BadRelease("campo ausente o fuera de orden"))
        };
        let signer = PublicKey::from_hex(&field(&mut lines, "signer")?)?;
        let package_hash = Hash::from_hex(&field(&mut lines, "package")?)?;
        let signature = Signature::from_hex(&field(&mut lines, "signature")?)?;
        if lines.next().is_some() { return Err(ManifestError::BadRelease("líneas sobrantes en la cabecera")); }
        Ok(Self { manifest_toml: toml.to_string(), package_hash, signer, signature })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "id=\"acme.tool\"\nname=\"T\"\nversion=\"1.0.0\"\nkind=\"plugin\"\nentry=\"p.wasm\"\n";

    #[test]
    fn sign_verify_roundtrip_through_text() {
        let sk = SigningKey::from_seed([3; 32]);
        let r = SignedRelease::sign(M, tamila_b3::hash(b"pkg"), &sk).unwrap();
        let back = SignedRelease::decode(&r.encode()).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.verify(&[sk.public()]).unwrap().id, "acme.tool");
        assert!(back.verify(&[]).is_ok(), "lista vacía = cualquier firmante válido");
    }

    #[test]
    fn tampering_and_trust() {
        let sk = SigningKey::from_seed([3; 32]);
        let other = SigningKey::from_seed([4; 32]);
        let r = SignedRelease::sign(M, tamila_b3::hash(b"pkg"), &sk).unwrap();
        // paquete cambiado
        assert!(SignedRelease { package_hash: tamila_b3::hash(b"evil"), ..r.clone() }.verify(&[]).is_err());
        // manifiesto cambiado (versión)
        assert!(SignedRelease { manifest_toml: M.replace("1.0.0", "9.9.9"), ..r.clone() }.verify(&[]).is_err());
        // firmante no confiable
        assert!(matches!(r.verify(&[other.public()]), Err(ManifestError::UntrustedSigner(_))));
        // firma de otro contexto no vale como release
        let wrong = SignedRelease { signature: sk.sign("otro", b"x"), ..r.clone() };
        assert!(wrong.verify(&[]).is_err());
        // no se firman manifiestos inválidos
        assert!(SignedRelease::sign("id = \"x\"", tamila_b3::hash(b""), &sk).is_err());
        // formato malformado
        for bad in ["", "tamila-release v1\n---\n", "otro\nsigner: 00\n---\nx", "tamila-release v1\nsigner: zz\npackage: 00\nsignature: 00\n---\nx"] {
            assert!(SignedRelease::decode(bad).is_err(), "{bad:?}");
        }
    }
}
