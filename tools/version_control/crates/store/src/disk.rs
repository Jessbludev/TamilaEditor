use crate::codec::{choose_codec, decode_payload, encode_frame, parse_frame, zstd_compress, Codec, Tier, HEADER_LEN};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime},
};
use tamila_b3::{hash, Hash};
use tamila_vcs_core::{ObjectStore, StoreError};

type Result<T> = std::result::Result<T, StoreError>;
static TMP: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

#[derive(Debug, Clone)]
pub struct StoreConfig {
    /// Caché hot (objetos decodificados) acotada en bytes.
    pub hot_cache_bytes: usize,
    pub zstd_level: i32,
    /// Si un objeto ya existente es más viejo que esto, `put` refresca su mtime: protege contra el GC
    /// a un escritor que reutiliza (dedupe) un objeto huérfano. El periodo de gracia del GC debe ser >> este valor.
    pub touch_after: Duration,
}
impl Default for StoreConfig {
    fn default() -> Self { Self { hot_cache_bytes: 64 << 20, zstd_level: 12, touch_after: Duration::from_secs(600) } }
}

struct HotCache { cap: usize, used: usize, map: HashMap<Hash, std::sync::Arc<Vec<u8>>>, order: VecDeque<Hash> }
impl HotCache {
    fn get(&mut self, h: &Hash) -> Option<std::sync::Arc<Vec<u8>>> {
        let v = self.map.get(h)?.clone();
        if let Some(i) = self.order.iter().position(|x| x == h) { self.order.remove(i); }
        self.order.push_back(*h);
        Some(v)
    }
    fn put(&mut self, h: Hash, v: Vec<u8>) {
        // un objeto enorme no debe desalojar todo el working set
        if v.len() > self.cap / 4 || self.map.contains_key(&h) { return; }
        self.used += v.len();
        self.map.insert(h, std::sync::Arc::new(v));
        self.order.push_back(h);
        while self.used > self.cap {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(v) = self.map.remove(&old) { self.used -= v.len(); }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreStats {
    pub objects: u64,
    pub stored_bytes: u64,
    pub raw_bytes: u64,
    /// Objetos por codec: `[raw, lz4, zstd]`.
    pub by_codec: [u64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DensifyOptions {
    /// Solo objetos cuyo mtime sea más antiguo que esto (los recientes siguen "warm").
    pub min_age: Duration,
    /// Tope de bytes (sin comprimir) a procesar en esta pasada.
    pub budget_bytes: u64,
    /// Tope de tiempo de reloj: el worker cede el control al terminar el slice.
    pub max_time: Duration,
}
impl Default for DensifyOptions {
    fn default() -> Self { Self { min_age: Duration::from_secs(3600), budget_bytes: 256 << 20, max_time: Duration::from_millis(2) } }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DensifyStats { pub examined: u64, pub converted: u64, pub saved_bytes: u64, pub budget_exhausted: bool }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GcStats { pub removed: u64, pub freed_bytes: u64, pub kept: u64, pub skipped_young: u64 }

pub struct DiskStore {
    root: PathBuf,
    cfg: StoreConfig,
    cache: Mutex<HotCache>,
}

pub(crate) fn fsync_dir(p: &Path) {
    #[cfg(unix)]
    if let Ok(d) = fs::File::open(p) { let _ = d.sync_all(); }
    #[cfg(not(unix))]
    let _ = p;
}

/// datos → fsync → rename → fsync(dir).
pub(crate) fn write_atomic(tmp_dir: &Path, dest: &Path, bytes: &[u8], keep_mtime: Option<SystemTime>) -> io::Result<()> {
    let parent = dest.parent().expect("destino con directorio");
    fs::create_dir_all(parent)?;
    fs::create_dir_all(tmp_dir)?;
    let tmp = tmp_dir.join(format!("{}-{}", std::process::id(), TMP.fetch_add(1, Ordering::Relaxed)));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        if let Some(t) = keep_mtime { f.set_modified(t)?; }
        f.sync_all()?;
        fs::rename(&tmp, dest)
    })();
    if res.is_err() { let _ = fs::remove_file(&tmp); }
    res?;
    fsync_dir(parent);
    Ok(())
}

impl DiskStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> { Self::open_with(root, StoreConfig::default()) }

    pub fn open_with(root: impl Into<PathBuf>, cfg: StoreConfig) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("objects"))?;
        fs::create_dir_all(root.join("tmp"))?;
        for e in fs::read_dir(root.join("tmp"))? { let _ = fs::remove_file(e?.path()); } // restos de caídas
        let cache = Mutex::new(HotCache { cap: cfg.hot_cache_bytes, used: 0, map: HashMap::new(), order: VecDeque::new() });
        Ok(Self { root, cfg, cache })
    }

    pub fn root(&self) -> &Path { &self.root }
    pub fn object_path(&self, h: &Hash) -> PathBuf {
        let hex = h.to_hex();
        self.root.join("objects").join(&hex[..2]).join(&hex[2..])
    }

    fn read_frame_bytes(&self, h: &Hash) -> Result<Vec<u8>> {
        fs::read(self.object_path(h)).map_err(|e| if e.kind() == io::ErrorKind::NotFound { StoreError::NotFound(*h) } else { e.into() })
    }

    /// Codec con el que está guardado el objeto (lee solo la cabecera).
    pub fn codec_of(&self, h: &Hash) -> Result<Codec> {
        let mut b = [0u8; HEADER_LEN];
        fs::File::open(self.object_path(h)).map_err(|e| if e.kind() == io::ErrorKind::NotFound { StoreError::NotFound(*h) } else { e.into() })?.read_exact(&mut b).map_err(|_| StoreError::Corrupt(*h))?;
        parse_frame(&b).map(|f| f.codec).ok_or(StoreError::Corrupt(*h))
    }
    pub fn tier_of(&self, h: &Hash) -> Result<Tier> { Ok(Tier::of(self.codec_of(h)?)) }

    fn list_files(&self) -> Result<Vec<(Hash, PathBuf)>> {
        let mut out = Vec::new();
        for d in fs::read_dir(self.root.join("objects"))? {
            let d = d?;
            let Some(prefix) = d.file_name().to_str().map(str::to_string) else { continue };
            if prefix.len() != 2 || !d.file_type()?.is_dir() { continue; }
            for f in fs::read_dir(d.path())? {
                let f = f?;
                let Some(rest) = f.file_name().to_str().map(str::to_string) else { continue };
                if let Ok(h) = Hash::from_hex(&format!("{prefix}{rest}")) { out.push((h, f.path())); }
            }
        }
        out.sort();
        Ok(out)
    }
    pub fn list(&self) -> Result<Vec<Hash>> { Ok(self.list_files()?.into_iter().map(|(h, _)| h).collect()) }

    pub fn stats(&self) -> Result<StoreStats> {
        let mut s = StoreStats::default();
        for (h, p) in self.list_files()? {
            let mut hdr = [0u8; HEADER_LEN];
            if fs::File::open(&p)?.read_exact(&mut hdr).is_err() { continue; }
            let Some(f) = parse_frame(&hdr) else { continue };
            s.objects += 1;
            s.stored_bytes += fs::metadata(&p)?.len();
            s.raw_bytes += f.raw_len;
            s.by_codec[f.codec as usize] += 1;
            let _ = h;
        }
        Ok(s)
    }

    /// Recomprime a Zstd (tier cold) los objetos LZ4 suficientemente viejos. Pensado para un worker de
    /// fondo: respeta `budget_bytes` y `max_time` por pasada y nunca bloquea el hilo del editor.
    pub fn densify(&self, o: &DensifyOptions) -> Result<DensifyStats> {
        let (start, now) = (Instant::now(), SystemTime::now());
        let (mut st, mut processed) = (DensifyStats::default(), 0u64);
        for (h, p) in self.list_files()? {
            if start.elapsed() >= o.max_time || processed >= o.budget_bytes { st.budget_exhausted = true; break; }
            let md = fs::metadata(&p)?;
            let mtime = md.modified()?;
            if now.duration_since(mtime).unwrap_or_default() < o.min_age { continue; }
            let bytes = fs::read(&p)?;
            let Some(f) = parse_frame(&bytes) else { continue };
            if f.codec != Codec::Lz4 { continue; }
            st.examined += 1;
            processed += f.raw_len;
            let raw = decode_payload(&f).map_err(|_| StoreError::Corrupt(h))?;
            let z = zstd_compress(&raw, self.cfg.zstd_level)?;
            if (z.len() as f64) >= f.payload.len() as f64 * 0.9 { continue; } // no compensa
            let frame = encode_frame(Codec::Zstd, raw.len(), &z);
            write_atomic(&self.root.join("tmp"), &p, &frame, Some(mtime))?; // conserva mtime: no "rejuvenece" para el GC
            st.converted += 1;
            st.saved_bytes += bytes.len().saturating_sub(frame.len()) as u64;
        }
        Ok(st)
    }

    /// Elimina objetos que no están en `live` y cuyo mtime supera `grace` (protege a escritores concurrentes).
    pub fn gc(&self, live: &HashSet<Hash>, grace: Duration) -> Result<GcStats> {
        let (now, mut st) = (SystemTime::now(), GcStats::default());
        for (h, p) in self.list_files()? {
            if live.contains(&h) { st.kept += 1; continue; }
            let md = fs::metadata(&p)?;
            if now.duration_since(md.modified()?).unwrap_or_default() < grace { st.skipped_young += 1; continue; }
            fs::remove_file(&p)?;
            lock(&self.cache).map.remove(&h);
            st.removed += 1;
            st.freed_bytes += md.len();
        }
        Ok(st)
    }

    /// Decodifica y verifica el hash de TODOS los objetos (fsck del almacenamiento). Devuelve los corruptos.
    pub fn verify_all(&self) -> Result<Vec<Hash>> {
        let mut bad = Vec::new();
        for (h, p) in self.list_files()? {
            let ok = fs::read(&p).ok().and_then(|b| parse_frame(&b).and_then(|f| decode_payload(&f).ok())).is_some_and(|raw| hash(&raw) == h);
            if !ok { bad.push(h); }
        }
        Ok(bad)
    }
}

impl ObjectStore for DiskStore {
    fn put(&self, data: &[u8]) -> Result<Hash> {
        let h = hash(data);
        let path = self.object_path(&h);
        if let Ok(md) = fs::metadata(&path) {
            if md.modified().ok().and_then(|m| SystemTime::now().duration_since(m).ok()).is_some_and(|age| age > self.cfg.touch_after) {
                if let Ok(f) = fs::OpenOptions::new().write(true).open(&path) { let _ = f.set_modified(SystemTime::now()); }
            }
            return Ok(h);
        }
        let (codec, payload) = choose_codec(data);
        let frame = encode_frame(codec, data.len(), payload.as_deref().unwrap_or(data));
        write_atomic(&self.root.join("tmp"), &path, &frame, None)?;
        Ok(h)
    }

    fn get(&self, h: &Hash) -> Result<Vec<u8>> {
        if let Some(v) = lock(&self.cache).get(h) { return Ok((*v).clone()); }
        let bytes = self.read_frame_bytes(h)?;
        let raw = parse_frame(&bytes).ok_or(StoreError::Corrupt(*h)).and_then(|f| decode_payload(&f).map_err(|_| StoreError::Corrupt(*h)))?;
        if hash(&raw) != *h { return Err(StoreError::Corrupt(*h)); }
        lock(&self.cache).put(*h, raw.clone());
        Ok(raw)
    }

    fn contains(&self, h: &Hash) -> Result<bool> { Ok(self.object_path(h).is_file()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(n: usize) -> Vec<u8> { "tamila vcs ".repeat(n).into_bytes() }
    fn noise(n: usize) -> Vec<u8> { let mut x = 0x9E37_79B9u32; (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x >> 8) as u8 }).collect() }
    fn age(p: &Path, secs: u64) { fs::File::options().write(true).open(p).unwrap().set_modified(SystemTime::now() - Duration::from_secs(secs)).unwrap(); }

    #[test]
    fn put_get_codecs_and_dedupe() {
        let d = tempfile::tempdir().unwrap();
        let s = DiskStore::open(d.path()).unwrap();
        let (t, n, tiny) = (text(2000), noise(40_000), b"x".to_vec());
        let (ht, hn, hx) = (s.put(&t).unwrap(), s.put(&n).unwrap(), s.put(&tiny).unwrap());
        assert_eq!((s.codec_of(&ht).unwrap(), s.codec_of(&hn).unwrap(), s.codec_of(&hx).unwrap()), (Codec::Lz4, Codec::Raw, Codec::Raw));
        assert!(fs::metadata(s.object_path(&ht)).unwrap().len() < t.len() as u64 / 4);
        for (h, v) in [(ht, &t), (hn, &n), (hx, &tiny)] { assert_eq!(&s.get(&h).unwrap(), v); }
        assert_eq!(s.put(&t).unwrap(), ht);
        assert_eq!(s.list().unwrap().len(), 3);
        assert!(s.contains(&ht).unwrap() && !s.contains(&hash(b"zzz")).unwrap());
        assert!(matches!(s.get(&hash(b"zzz")), Err(StoreError::NotFound(_))));
        let st = s.stats().unwrap();
        assert_eq!((st.objects, st.by_codec), (3, [2, 1, 0]));
        assert!(st.stored_bytes < st.raw_bytes + 3 * HEADER_LEN as u64);
        assert_eq!(s.tier_of(&ht).unwrap(), Tier::Warm);
        // reabrir limpia tmp huérfanos y conserva objetos
        fs::write(d.path().join("tmp/9-9"), b"residuo").unwrap();
        let s2 = DiskStore::open(d.path()).unwrap();
        assert_eq!(fs::read_dir(d.path().join("tmp")).unwrap().count(), 0);
        assert_eq!(s2.get(&ht).unwrap(), t);
    }

    #[test]
    fn corruption_is_detected_everywhere() {
        let d = tempfile::tempdir().unwrap();
        let s = DiskStore::open_with(d.path(), StoreConfig { hot_cache_bytes: 0, ..Default::default() }).unwrap();
        let hs: Vec<Hash> = [text(2000), noise(5000)].iter().map(|v| s.put(v).unwrap()).collect();
        // 1) bit-flip en el payload (LZ4 y raw)
        for h in &hs {
            let p = s.object_path(h);
            let mut b = fs::read(&p).unwrap();
            let last = b.len() - 1;
            b[last] ^= 0x01;
            b[HEADER_LEN + 2] ^= 0x80;
            fs::write(&p, b).unwrap();
            assert!(matches!(s.get(h), Err(StoreError::Corrupt(_))), "{h}");
        }
        assert_eq!(s.verify_all().unwrap().len(), 2);
        // 2) truncado y basura
        let h = s.put(&text(10)).unwrap();
        fs::write(s.object_path(&h), b"TO").unwrap();
        assert!(matches!(s.get(&h), Err(StoreError::Corrupt(_))));
        fs::write(s.object_path(&h), vec![0u8; 64]).unwrap();
        assert!(matches!(s.get(&h), Err(StoreError::Corrupt(_))));
    }

    #[test]
    fn densify_moves_old_lz4_to_cold_without_changing_content() {
        let d = tempfile::tempdir().unwrap();
        let s = DiskStore::open(d.path()).unwrap();
        let big: Vec<u8> = (0..60_000u32).flat_map(|i| format!("línea {} del log\n", i % 977).into_bytes()).collect();
        let (hb, hn) = (s.put(&big).unwrap(), s.put(&noise(9000)).unwrap());
        let (young, old) = (fs::metadata(s.object_path(&hb)).unwrap().len(), ());
        let _ = old;
        // objetos recientes no se tocan
        let st = s.densify(&DensifyOptions { min_age: Duration::from_secs(3600), max_time: Duration::from_secs(5), ..Default::default() }).unwrap();
        assert_eq!(st.converted, 0);
        age(&s.object_path(&hb), 7200);
        age(&s.object_path(&hn), 7200);
        let st = s.densify(&DensifyOptions { min_age: Duration::from_secs(3600), max_time: Duration::from_secs(5), ..Default::default() }).unwrap();
        assert_eq!((st.converted, st.examined), (1, 1), "el objeto raw no se re-procesa");
        assert_eq!((s.codec_of(&hb).unwrap(), s.tier_of(&hb).unwrap()), (Codec::Zstd, Tier::Cold));
        assert!(fs::metadata(s.object_path(&hb)).unwrap().len() < young, "Zstd es más denso que LZ4");
        assert!(st.saved_bytes > 0);
        assert_eq!(s.get(&hb).unwrap(), big);
        // el mtime original se conserva (no rejuvenece para el GC)
        let age_after = SystemTime::now().duration_since(fs::metadata(s.object_path(&hb)).unwrap().modified().unwrap()).unwrap();
        assert!(age_after > Duration::from_secs(7000));
        // idempotente
        assert_eq!(s.densify(&DensifyOptions { min_age: Duration::from_secs(1), max_time: Duration::from_secs(5), ..Default::default() }).unwrap().converted, 0);
        // presupuesto: con 0 bytes no hace nada y lo indica
        let z = s.densify(&DensifyOptions { min_age: Duration::ZERO, budget_bytes: 0, max_time: Duration::from_secs(5) }).unwrap();
        assert!(z.budget_exhausted && z.converted == 0);
    }

    #[test]
    fn gc_respects_live_set_and_grace_and_touch_protects_reuse() {
        let d = tempfile::tempdir().unwrap();
        let s = DiskStore::open_with(d.path(), StoreConfig { touch_after: Duration::from_secs(60), ..Default::default() }).unwrap();
        let (a, b, c) = (s.put(b"vivo vivo vivo vivo").unwrap(), s.put(b"huerfano viejo").unwrap(), s.put(b"huerfano joven").unwrap());
        for h in [&a, &b] { age(&s.object_path(h), 10 * 86400); }
        let live = HashSet::from([a]);
        let st = s.gc(&live, Duration::from_secs(7 * 86400)).unwrap();
        assert_eq!((st.removed, st.kept, st.skipped_young), (1, 1, 1));
        assert!(!s.contains(&b).unwrap() && s.contains(&c).unwrap() && s.contains(&a).unwrap());
        // un escritor reutiliza un huérfano viejo (dedupe): put refresca el mtime y el GC ya no lo borra
        age(&s.object_path(&c), 10 * 86400);
        s.put(b"huerfano joven").unwrap();
        let st = s.gc(&live, Duration::from_secs(7 * 86400)).unwrap();
        assert_eq!((st.removed, st.skipped_young), (0, 1));
        assert!(s.contains(&c).unwrap());
    }

    #[test]
    fn hot_cache_serves_reads_and_is_bounded() {
        let d = tempfile::tempdir().unwrap();
        let s = DiskStore::open_with(d.path(), StoreConfig { hot_cache_bytes: 10_000, ..Default::default() }).unwrap();
        let small = noise(2000);
        let h = s.put(&small).unwrap();
        assert_eq!(s.get(&h).unwrap(), small);
        fs::remove_file(s.object_path(&h)).unwrap(); // si sigue legible, vino de la caché hot
        assert_eq!(s.get(&h).unwrap(), small);
        // un objeto > cap/4 no entra en la caché (no desaloja el working set)
        let big = noise(5000);
        let hb = s.put(&big).unwrap();
        s.get(&hb).unwrap();
        fs::remove_file(s.object_path(&hb)).unwrap();
        assert!(s.get(&hb).is_err());
        assert!(lock(&s.cache).used <= 10_000);
    }
}
