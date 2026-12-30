//! Chunking: tamaño fijo o content-defined (gear hash, estilo FastCDC simplificado).
use std::io::{self, Read};

const fn gear_table() -> [u64; 256] {
    let mut t = [0u64; 256];
    let mut s: u64 = 0;
    let mut i = 0;
    while i < 256 {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        t[i] = z ^ (z >> 31);
        i += 1;
    }
    t
}
static GEAR: [u64; 256] = gear_table();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chunker {
    Fixed { size: usize },
    Cdc { min: usize, avg: usize, max: usize },
}

impl Chunker {
    pub const MAX_ALLOWED: usize = 32 * 1024 * 1024;
    pub fn default_cdc() -> Self { Chunker::Cdc { min: 16 * 1024, avg: 64 * 1024, max: 256 * 1024 } }
    pub fn max_chunk(&self) -> usize {
        match *self { Chunker::Fixed { size } => size, Chunker::Cdc { max, .. } => max }
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        match *self {
            Chunker::Fixed { size } if size == 0 || size > Self::MAX_ALLOWED => Err("tamaño fijo fuera de rango"),
            Chunker::Cdc { min, avg, max } if !(0 < min && min <= avg && avg <= max && max <= Self::MAX_ALLOWED) => {
                Err("CDC requiere 0 < min <= avg <= max <= 32MiB")
            }
            _ => Ok(()),
        }
    }

    /// Longitud del primer chunk de `buf`. `buf` debe contener `max_chunk()` bytes
    /// o ser el final del stream. Devuelve 0 solo si `buf` está vacío.
    pub fn next_cut(&self, buf: &[u8]) -> usize {
        match *self {
            Chunker::Fixed { size } => buf.len().min(size),
            Chunker::Cdc { min, avg, max } => {
                let end = buf.len().min(max);
                if end <= min { return end; }
                let bits = (avg.max(2).next_power_of_two().trailing_zeros()).min(40);
                let mask = ((1u64 << bits) - 1) << (64 - bits);
                let mut h: u64 = 0;
                for (i, &b) in buf[..end].iter().enumerate() {
                    h = (h << 1).wrapping_add(GEAR[b as usize]);
                    if i + 1 >= min && h & mask == 0 { return i + 1; }
                }
                end
            }
        }
    }

    /// Divide un bloque en memoria (útil para tests y archivos pequeños).
    pub fn split<'a>(&self, mut data: &'a [u8]) -> Vec<&'a [u8]> {
        let mut out = Vec::new();
        while !data.is_empty() {
            let n = self.next_cut(data);
            out.push(&data[..n]);
            data = &data[n..];
        }
        out
    }
}

/// Lee un `Read` y entrega chunks en streaming (memoria acotada a `max_chunk`).
pub struct ChunkReader<R: Read> {
    r: R,
    chunker: Chunker,
    buf: Vec<u8>,
    eof: bool,
}
impl<R: Read> ChunkReader<R> {
    pub fn new(r: R, chunker: Chunker) -> Self { Self { r, chunker, buf: Vec::new(), eof: false } }
    pub fn next_chunk(&mut self) -> io::Result<Option<Vec<u8>>> {
        let max = self.chunker.max_chunk();
        while !self.eof && self.buf.len() < max {
            let old = self.buf.len();
            self.buf.resize(max, 0);
            match self.r.read(&mut self.buf[old..]) {
                Ok(0) => { self.buf.truncate(old); self.eof = true; }
                Ok(n) => self.buf.truncate(old + n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => self.buf.truncate(old),
                Err(e) => { self.buf.truncate(old); return Err(e); }
            }
        }
        if self.buf.is_empty() { return Ok(None); }
        let n = self.chunker.next_cut(&self.buf);
        let rest = self.buf.split_off(n);
        Ok(Some(std::mem::replace(&mut self.buf, rest)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x >> 8) as u8 }).collect()
    }

    #[test]
    fn fixed_and_cdc_reassemble_and_respect_bounds() {
        let data = noise(1_000_000, 42);
        for ch in [Chunker::Fixed { size: 4096 }, Chunker::Cdc { min: 2048, avg: 8192, max: 32768 }] {
            let parts = ch.split(&data);
            assert_eq!(parts.concat(), data);
            let (last, init) = parts.split_last().unwrap();
            for p in init { assert!(p.len() <= ch.max_chunk()); }
            if let Chunker::Cdc { min, max, .. } = ch {
                assert!(init.iter().all(|p| p.len() >= min && p.len() <= max));
                assert!(last.len() <= max);
            }
        }
    }
    #[test]
    fn reader_matches_split() {
        let data = noise(300_000, 7);
        let ch = Chunker::Cdc { min: 1024, avg: 4096, max: 16384 };
        let mut r = ChunkReader::new(&data[..], ch);
        let mut got = Vec::new();
        while let Some(c) = r.next_chunk().unwrap() { got.push(c); }
        let want: Vec<Vec<u8>> = ch.split(&data).into_iter().map(|s| s.to_vec()).collect();
        assert_eq!(got, want);
    }
    #[test]
    fn cdc_resyncs_after_insertion() {
        // Insertar bytes al inicio debe preservar la mayoría de los chunks posteriores.
        let base = noise(400_000, 99);
        let mut edited = vec![1, 2, 3, 4, 5, 6, 7];
        edited.extend_from_slice(&base);
        let ch = Chunker::Cdc { min: 1024, avg: 4096, max: 16384 };
        let a: std::collections::HashSet<_> = ch.split(&base).into_iter().map(|c| tamila_b3::hash(c)).collect();
        let b: Vec<_> = ch.split(&edited).into_iter().map(|c| tamila_b3::hash(c)).collect();
        let shared = b.iter().filter(|h| a.contains(h)).count();
        assert!(shared * 10 >= b.len() * 9, "compartidos {shared}/{}", b.len());
    }
    #[test]
    fn validation() {
        assert!(Chunker::Fixed { size: 0 }.validate().is_err());
        assert!(Chunker::Cdc { min: 10, avg: 5, max: 20 }.validate().is_err());
        assert!(Chunker::default_cdc().validate().is_ok());
    }
}
