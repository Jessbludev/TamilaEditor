use crate::{utils::{get_varint, put_varint, unzigzag, zigzag, MAX_FIELD}, ProtoError, Result};

/// Escritor little-endian con varints.
#[derive(Default, Debug)]
pub struct BufWriter(Vec<u8>);

impl BufWriter {
    pub fn new() -> Self { Self::default() }
    pub fn with_capacity(n: usize) -> Self { Self(Vec::with_capacity(n)) }
    pub fn into_vec(self) -> Vec<u8> { self.0 }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn u8(&mut self, v: u8) -> &mut Self { self.0.push(v); self }
    pub fn bool(&mut self, v: bool) -> &mut Self { self.u8(v as u8) }
    pub fn u16(&mut self, v: u16) -> &mut Self { self.0.extend_from_slice(&v.to_le_bytes()); self }
    pub fn u32(&mut self, v: u32) -> &mut Self { self.0.extend_from_slice(&v.to_le_bytes()); self }
    pub fn u64(&mut self, v: u64) -> &mut Self { self.0.extend_from_slice(&v.to_le_bytes()); self }
    pub fn f32(&mut self, v: f32) -> &mut Self { self.u32(v.to_bits()) }
    pub fn f64(&mut self, v: f64) -> &mut Self { self.u64(v.to_bits()) }
    pub fn varint(&mut self, v: u64) -> &mut Self { put_varint(v, &mut self.0); self }
    pub fn varint_i64(&mut self, v: i64) -> &mut Self { self.varint(zigzag(v)) }
    pub fn raw(&mut self, b: &[u8]) -> &mut Self { self.0.extend_from_slice(b); self }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self { self.varint(b.len() as u64); self.raw(b) }
    pub fn str(&mut self, s: &str) -> &mut Self { self.bytes(s.as_bytes()) }
}

/// Lector con comprobación de límites: ningún campo puede provocar pánico ni reservas enormes.
pub struct BufReader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> BufReader<'a> {
    pub fn new(b: &'a [u8]) -> Self { Self { b, pos: 0 } }
    pub fn remaining(&self) -> usize { self.b.len() - self.pos }
    pub fn is_empty(&self) -> bool { self.remaining() == 0 }
    /// Falla si quedan bytes sin leer.
    pub fn finish(&self) -> Result<()> {
        if self.is_empty() { Ok(()) } else { Err(ProtoError::TrailingBytes(self.remaining())) }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n { return Err(ProtoError::Truncated); }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8> { Ok(self.take(1)?[0]) }
    pub fn bool(&mut self) -> Result<bool> {
        match self.u8()? { 0 => Ok(false), 1 => Ok(true), t => Err(ProtoError::BadTag(t)) }
    }
    pub fn u16(&mut self) -> Result<u16> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    pub fn u32(&mut self) -> Result<u32> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn u64(&mut self) -> Result<u64> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    pub fn f32(&mut self) -> Result<f32> { Ok(f32::from_bits(self.u32()?)) }
    pub fn f64(&mut self) -> Result<f64> { Ok(f64::from_bits(self.u64()?)) }
    pub fn varint(&mut self) -> Result<u64> {
        let (v, n) = get_varint(&self.b[self.pos..])?;
        self.pos += n;
        Ok(v)
    }
    pub fn varint_i64(&mut self) -> Result<i64> { Ok(unzigzag(self.varint()?)) }
    pub fn raw(&mut self, n: usize) -> Result<&'a [u8]> { self.take(n) }
    pub fn bytes(&mut self) -> Result<&'a [u8]> { self.bytes_max(MAX_FIELD) }
    pub fn bytes_max(&mut self, max: usize) -> Result<&'a [u8]> {
        let n = self.varint()?;
        if n > max as u64 { return Err(ProtoError::TooLarge(n.min(usize::MAX as u64) as usize, max)); }
        self.take(n as usize)
    }
    pub fn str(&mut self) -> Result<&'a str> { self.str_max(MAX_FIELD) }
    pub fn str_max(&mut self, max: usize) -> Result<&'a str> {
        std::str::from_utf8(self.bytes_max(max)?).map_err(|_| ProtoError::Utf8)
    }
    /// Longitud de colección con tope, para no reservar memoria por un conteo hostil.
    pub fn count(&mut self, max: usize) -> Result<usize> {
        let n = self.varint()?;
        if n > max as u64 { return Err(ProtoError::TooLarge(n.min(usize::MAX as u64) as usize, max)); }
        Ok(n as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_all_types() {
        let mut w = BufWriter::new();
        w.u8(7).bool(true).u16(500).u32(70_000).u64(u64::MAX).f32(1.5).f64(-2.25).varint(300).varint_i64(-42).str("héllo").bytes(&[1, 2, 3]);
        let v = w.into_vec();
        let mut r = BufReader::new(&v);
        assert_eq!(r.u8().unwrap(), 7);
        assert!(r.bool().unwrap());
        assert_eq!(r.u16().unwrap(), 500);
        assert_eq!(r.u32().unwrap(), 70_000);
        assert_eq!(r.u64().unwrap(), u64::MAX);
        assert_eq!(r.f32().unwrap(), 1.5);
        assert_eq!(r.f64().unwrap(), -2.25);
        assert_eq!(r.varint().unwrap(), 300);
        assert_eq!(r.varint_i64().unwrap(), -42);
        assert_eq!(r.str().unwrap(), "héllo");
        assert_eq!(r.bytes().unwrap(), [1, 2, 3]);
        r.finish().unwrap();
    }
    #[test]
    fn hostile_inputs_do_not_panic_or_allocate() {
        let mut w = BufWriter::new();
        w.varint(u64::MAX);
        assert!(matches!(BufReader::new(&w.into_vec()).bytes(), Err(ProtoError::TooLarge(..))));
        assert_eq!(BufReader::new(&[5, 1]).bytes(), Err(ProtoError::Truncated));
        assert_eq!(BufReader::new(&[2, 0xFF, 0xFE]).str(), Err(ProtoError::Utf8));
        assert_eq!(BufReader::new(&[2]).bool(), Err(ProtoError::BadTag(2)));
        assert!(BufReader::new(&[1, 2]).finish().is_err());
        assert!(BufReader::new(&[0xFF; 3]).count(10).is_err());
    }
}
