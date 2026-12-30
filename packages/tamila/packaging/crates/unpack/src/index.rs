use crate::types::{Result, UnpackError};
use std::io::{Read, Seek, SeekFrom};
use tamila_b3::hash;
use tamila_format::{validate_index, Footer, FormatError, Header, Index, Limits, FOOTER_LEN, HEADER_LEN};

const MAX_INDEX_BYTES: u64 = 1 << 30;

/// Lee header + footer + índice, verificando magic, versión, hash del índice y estructura.
pub fn read_index<R: Read + Seek>(r: &mut R, limits: &Limits) -> Result<(Footer, Index, u64)> {
    let len = r.seek(SeekFrom::End(0))?;
    if len < HEADER_LEN + FOOTER_LEN { return Err(FormatError::Truncated.into()); }
    let mut hb = [0u8; HEADER_LEN as usize];
    r.seek(SeekFrom::Start(0))?;
    r.read_exact(&mut hb)?;
    Header::decode(&hb)?;
    let mut fb = [0u8; FOOTER_LEN as usize];
    r.seek(SeekFrom::Start(len - FOOTER_LEN))?;
    r.read_exact(&mut fb)?;
    let footer = Footer::decode(&fb)?;
    let end = footer.index_offset.checked_add(footer.index_len);
    if footer.index_offset < HEADER_LEN || end != Some(len - FOOTER_LEN) || footer.index_len > MAX_INDEX_BYTES {
        return Err(UnpackError::Integrity("offsets de índice inconsistentes".into()));
    }
    let mut ib = vec![0u8; footer.index_len as usize];
    r.seek(SeekFrom::Start(footer.index_offset))?;
    r.read_exact(&mut ib)?;
    if hash(&ib) != footer.index_hash { return Err(UnpackError::Integrity("hash del índice no coincide".into())); }
    let index = Index::decode(&ib, limits)?;
    validate_index(&index, footer.index_offset, limits)?;
    Ok((footer, index, len))
}
