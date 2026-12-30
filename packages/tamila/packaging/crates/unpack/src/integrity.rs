use crate::{chunks::read_chunk, types::{Problem, Result, VerifyReport}};
use std::io::{Read, Seek};
use tamila_b3::Hasher;
use tamila_format::{EntryKind, Index};

/// Verifica todos los chunks (tamaño + hash) y el hash de contenido de cada archivo.
/// Acumula problemas en lugar de abortar en el primero.
pub fn verify<R: Read + Seek>(r: &mut R, idx: &Index) -> Result<VerifyReport> {
    let mut rep = VerifyReport::default();
    for e in idx.entries.iter().filter(|e| e.kind == EntryKind::File) {
        let mut h = Hasher::new();
        let mut size = 0u64;
        let mut broken = false;
        for c in &e.chunks {
            rep.chunks_checked += 1;
            match read_chunk(r, c) {
                Ok(raw) => { h.update(&raw); size += raw.len() as u64; rep.bytes_checked += raw.len() as u64; }
                Err(err) => { rep.problems.push(Problem { path: e.path.clone(), what: err.to_string() }); broken = true; }
            }
        }
        rep.files_checked += 1;
        if !broken && (size != e.size || h.finalize() != e.content_hash) {
            rep.problems.push(Problem { path: e.path.clone(), what: "hash de contenido o tamaño no coincide".into() });
        }
    }
    Ok(rep)
}
