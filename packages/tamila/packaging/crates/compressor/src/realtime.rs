//! Escritor de packs en streaming: los archivos se añaden a medida que llegan,
//! sin `Seek` ni conocer el conjunto completo de antemano (índice y footer al final).
use crate::{chucking::{ChunkReader, Chunker}, compression::{compress, CodecPolicy}, index::IndexBuilder, metadata::FileMeta, Error, Result};
use std::{collections::HashMap, io::{self, Read, Write}};
use tamila_b3::{hash, Hash, Hasher};
use tamila_format::{validate_index, ChunkRef, Codec, Entry, EntryKind, Footer, Header, Limits, FOOTER_LEN, HEADER_LEN, VERSION};

#[derive(Debug, Clone, Copy)]
pub struct PackOptions {
    pub chunker: Chunker,
    pub codec: CodecPolicy,
    pub reproducible: bool,
}
impl Default for PackOptions {
    fn default() -> Self { Self { chunker: Chunker::default_cdc(), codec: CodecPolicy::default(), reproducible: true } }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub files: u64,
    pub dirs: u64,
    pub chunks_written: u64,
    pub chunks_deduped: u64,
    pub raw_bytes: u64,
    /// Bytes de la región de datos (tras comprimir y deduplicar).
    pub stored_bytes: u64,
    pub pack_bytes: u64,
}

pub struct Progress<'a> {
    pub path: &'a str,
    pub stats: &'a Stats,
}

struct Counting<W> {
    inner: W,
    n: u64,
}
impl<W: Write> Write for Counting<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let k = self.inner.write(b)?;
        self.n += k as u64;
        Ok(k)
    }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

pub struct PackWriter<W: Write> {
    out: Counting<W>,
    opts: PackOptions,
    seen: HashMap<Hash, ChunkRef>,
    index: IndexBuilder,
    stats: Stats,
    on_progress: Option<Box<dyn FnMut(&Progress<'_>) + Send>>,
}

impl<W: Write> PackWriter<W> {
    pub fn new(out: W, opts: PackOptions) -> Result<Self> {
        opts.chunker.validate().map_err(Error::Options)?;
        let mut out = Counting { inner: out, n: 0 };
        out.write_all(&Header::new().encode())?;
        Ok(Self { out, opts, seen: HashMap::new(), index: IndexBuilder::new(), stats: Stats::default(), on_progress: None })
    }
    pub fn options(&self) -> &PackOptions { &self.opts }
    pub fn stats(&self) -> &Stats { &self.stats }
    pub fn on_progress(&mut self, f: impl FnMut(&Progress<'_>) + Send + 'static) { self.on_progress = Some(Box::new(f)); }

    fn notify(&mut self, path: &str) {
        if let Some(cb) = self.on_progress.as_mut() { cb(&Progress { path, stats: &self.stats }); }
    }

    /// Escribe un chunk ya almacenado (con dedupe por hash del contenido sin comprimir).
    pub fn push_stored_chunk(&mut self, h: Hash, codec: Codec, raw_len: u32, stored: &[u8]) -> Result<ChunkRef> {
        if let Some(c) = self.seen.get(&h) {
            if c.raw_len != raw_len { return Err(Error::Integrity("mismo hash con distinta longitud".into())); }
            self.stats.chunks_deduped += 1;
            return Ok(*c);
        }
        let stored_len = u32::try_from(stored.len()).map_err(|_| Error::Options("chunk demasiado grande"))?;
        let c = ChunkRef { offset: self.out.n, stored_len, raw_len, codec, hash: h };
        self.out.write_all(stored)?;
        self.seen.insert(h, c);
        self.stats.chunks_written += 1;
        self.stats.stored_bytes += stored_len as u64;
        Ok(c)
    }

    fn put_raw_chunk(&mut self, raw: &[u8]) -> Result<ChunkRef> {
        let h = hash(raw);
        if self.seen.contains_key(&h) { return self.push_stored_chunk(h, Codec::Store, raw.len() as u32, &[]); }
        let (codec, stored) = compress(self.opts.codec, raw)?;
        self.push_stored_chunk(h, codec, raw.len() as u32, &stored)
    }

    pub fn add_file<R: Read>(&mut self, path: &str, meta: FileMeta, r: R) -> Result<()> {
        tamila_format::validate_path(path)?;
        let mut chunks = Vec::new();
        let mut total = Hasher::new();
        let mut size = 0u64;
        let mut rd = ChunkReader::new(r, self.opts.chunker);
        while let Some(raw) = rd.next_chunk()? {
            total.update(&raw);
            size += raw.len() as u64;
            self.stats.raw_bytes += raw.len() as u64;
            chunks.push(self.put_raw_chunk(&raw)?);
        }
        self.index.push(Entry { path: path.into(), kind: EntryKind::File, mode: meta.mode, mtime: meta.mtime, size, content_hash: total.finalize(), chunks })?;
        self.stats.files += 1;
        self.notify(path);
        Ok(())
    }

    pub fn add_bytes(&mut self, path: &str, meta: FileMeta, data: &[u8]) -> Result<()> { self.add_file(path, meta, data) }

    pub fn add_dir(&mut self, path: &str, meta: FileMeta) -> Result<()> {
        self.index.push(Entry { path: path.into(), kind: EntryKind::Dir, mode: meta.mode, mtime: meta.mtime, size: 0, content_hash: Hash::ZERO, chunks: vec![] })?;
        self.stats.dirs += 1;
        self.notify(path);
        Ok(())
    }

    /// Inserta una entrada cuyos chunks ya fueron escritos con `push_stored_chunk`.
    pub fn push_entry(&mut self, e: Entry) -> Result<()> {
        match e.kind { EntryKind::File => { self.stats.files += 1; self.stats.raw_bytes += e.size; } EntryKind::Dir => self.stats.dirs += 1 }
        self.index.push(e)
    }

    /// Escribe índice + footer y devuelve el writer interno.
    pub fn finish(mut self) -> Result<(W, Stats)> {
        let index = self.index.build()?;
        let index_offset = self.out.n;
        validate_index(&index, index_offset, &Limits::default())?;
        let bytes = index.encode();
        self.out.write_all(&bytes)?;
        let footer = Footer { index_offset, index_len: bytes.len() as u64, index_hash: hash(&bytes), flags: 0, version: VERSION };
        self.out.write_all(&footer.encode())?;
        self.out.flush()?;
        self.stats.pack_bytes = self.out.n;
        debug_assert!(self.out.n >= HEADER_LEN + FOOTER_LEN);
        Ok((self.out.inner, self.stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tamila_format::Footer;

    fn parse(pack: &[u8]) -> tamila_format::Index {
        let f = Footer::decode(&pack[pack.len() - FOOTER_LEN as usize..]).unwrap();
        let ib = &pack[f.index_offset as usize..(f.index_offset + f.index_len) as usize];
        assert_eq!(hash(ib), f.index_hash);
        let idx = tamila_format::Index::decode(ib, &Limits::default()).unwrap();
        validate_index(&idx, f.index_offset, &Limits::default()).unwrap();
        idx
    }

    #[test]
    fn streaming_write_dedupes_and_is_valid() {
        let big: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let mut w = PackWriter::new(Vec::new(), PackOptions { chunker: Chunker::Fixed { size: 8192 }, ..Default::default() }).unwrap();
        w.add_bytes("a/one.bin", FileMeta::FILE, &big).unwrap();
        w.add_bytes("a/copy.bin", FileMeta::FILE, &big).unwrap();
        w.add_bytes("empty", FileMeta::FILE, b"").unwrap();
        let (pack, st) = w.finish().unwrap();
        assert_eq!(st.files, 3);
        assert!(st.chunks_deduped >= st.chunks_written, "{st:?}");
        let idx = parse(&pack);
        let one = idx.find("a/one.bin").unwrap();
        assert_eq!(one.size, 200_000);
        assert_eq!(one.content_hash, hash(&big));
        assert!(idx.find("a").is_some(), "directorio implícito");
        assert!(idx.find("empty").unwrap().chunks.is_empty());
    }

    #[test]
    fn reproducible_output() {
        let mk = || {
            let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
            w.add_bytes("x", FileMeta::FILE, b"hello hello hello").unwrap();
            w.add_bytes("y/z", FileMeta::EXEC, &vec![9u8; 100_000]).unwrap();
            w.finish().unwrap().0
        };
        assert_eq!(mk(), mk());
    }

    #[test]
    fn progress_and_invalid_path() {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c2 = calls.clone();
        let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
        w.on_progress(move |_| { c2.fetch_add(1, std::sync::atomic::Ordering::SeqCst); });
        w.add_bytes("a", FileMeta::FILE, b"1").unwrap();
        assert!(w.add_bytes("../evil", FileMeta::FILE, b"2").is_err());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
