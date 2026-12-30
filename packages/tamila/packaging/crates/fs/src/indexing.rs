//! Índice de assets sobre cualquier `FileSystem`: búsqueda por extensión, nombre y glob.
// BIG O por frame:
//   Índice (build)    : O(files · log files) una vez por reindexado; cold path, se paga una vez.
//   Búsqueda por ext  : O(1) de tabla hash + O(k) coincidentes, k = archivos con esa extensión.
//   Búsqueda por nombre: O(files · L) por pulsación, L = longitud del nombre; 0 asignaciones.
//   Glob              : O(files · d · l²) por consulta en el peor caso, d = segmentos del
//                        patrón, l = profundidad de la ruta; O(files · d) en el caso habitual.
use crate::{fs::{FileSystem, FsError, Metadata, NodeKind, Result}, location::VPath};
use std::collections::{BTreeMap, HashMap};

const MAX_ENTRIES: usize = 5_000_000;

/// Entrada del índice: metadatos del archivo y su nombre ya en minúsculas.
#[derive(Debug)]
struct Entry {
    meta: Metadata,
    /// Nombre de archivo en minúsculas ASCII, precalculado en `build`.
    /// Elimina el `to_ascii_lowercase()` —una asignación por archivo y por pulsación—
    /// que `find_by_name` pagaba en cada tecla.
    name_lower: String,
}

#[derive(Debug, Default)]
pub struct TreeIndex {
    files: BTreeMap<VPath, Entry>,
    by_ext: HashMap<String, Vec<VPath>>,
    dirs: usize,
}

impl TreeIndex {
    /// Recorre `root` (iterativo, sin recursión) y construye el índice.
    /// O(files · log files): una inserción en el `BTreeMap` por archivo. Cold path: indexar
    /// 20 k archivos una vez no justifica una estructura exótica; ese coste se paga por
    /// pulsación, no por frame.
    pub fn build(fs: &dyn FileSystem, root: &VPath) -> Result<Self> {
        let mut idx = Self::default();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in fs.read_dir(&dir)? {
                let path = dir.join(&e.name)?;
                match e.kind {
                    NodeKind::Dir => { idx.dirs += 1; stack.push(path); }
                    NodeKind::File => {
                        if idx.files.len() >= MAX_ENTRIES { return Err(FsError::InvalidPath("demasiados archivos".into())); }
                        let md = fs.metadata(&path)?;
                        if let Some(ext) = path.extension() { idx.by_ext.entry(ext.to_ascii_lowercase()).or_default().push(path.clone()); }
                        // `files` solo guarda rutas de archivo → `file_name()` siempre es `Some`.
                        let name_lower = path.file_name().unwrap_or("").to_ascii_lowercase();
                        idx.files.insert(path, Entry { meta: md, name_lower });
                    }
                }
            }
        }
        for v in idx.by_ext.values_mut() { v.sort(); }
        Ok(idx)
    }

    pub fn len(&self) -> usize { self.files.len() }
    pub fn is_empty(&self) -> bool { self.files.is_empty() }
    pub fn dir_count(&self) -> usize { self.dirs }
    pub fn total_bytes(&self) -> u64 { self.files.values().map(|e| e.meta.size).sum() }
    pub fn get(&self, p: &VPath) -> Option<&Metadata> { self.files.get(p).map(|e| &e.meta) }
    pub fn iter(&self) -> impl Iterator<Item = (&VPath, &Metadata)> { self.files.iter().map(|(p, e)| (p, &e.meta)) }

    pub fn find_by_ext(&self, ext: &str) -> &[VPath] {
        self.by_ext.get(&ext.trim_start_matches('.').to_ascii_lowercase()).map_or(&[], Vec::as_slice)
    }
    /// Subcadena en el nombre de archivo (sin distinguir mayúsculas).
    /// O(files · L) por pulsación, L = longitud del nombre: una comparación por archivo.
    /// 0 asignaciones por pulsación: el nombre en minúsculas está precalculado en `build`
    /// (antes: un `String` nuevo por archivo y por pulsación).
    pub fn find_by_name(&self, needle: &str) -> Vec<&VPath> {
        let n = needle.to_ascii_lowercase();
        self.files.iter().filter(|(_, e)| e.name_lower.contains(&n)).map(|(p, _)| p).collect()
    }
    /// Glob relativo a la raíz del FS: `*` (sin `/`), `?`, `**` (cero o más directorios).
    /// O(files · d · l²) por consulta en el peor caso, d = segmentos del patrón, l = profundidad
    /// de la ruta; O(files · d) en el caso habitual. 0 asignaciones por archivo: los segmentos
    /// de la ruta y el memo se reutilizan entre archivos.
    pub fn glob(&self, pattern: &str) -> Vec<&VPath> {
        let pat = compile_glob(pattern);
        let mut comps: Vec<(u32, u32)> = Vec::new();
        let mut memo = Memo::new();
        self.files.keys().filter(|p| match_glob(&pat, &mut comps, &mut memo, p)).collect()
    }
}

/// Segmento de un patrón de glob ya compilado.
enum Seg<'a> {
    /// Sin `*` ni `?`: se compara por igualdad exacta.
    Literal(&'a str),
    /// Con `*` o `?` dentro del mismo directorio.
    Wild(&'a str),
    /// `**`: cero o más directorios.
    DoubleStar,
}

// Compila el patrón una vez por consulta.
// O(d) con d = segmentos del patrón: una asignación por consulta, amortizada sobre `files`.
fn compile_glob(pattern: &str) -> Vec<Seg<'_>> {
    pattern.trim_start_matches('/').split('/').map(|seg| {
        if seg == "**" { Seg::DoubleStar }
        else if seg.contains('*') || seg.contains('?') { Seg::Wild(seg) }
        else { Seg::Literal(seg) }
    }).collect()
}

/// Memo de estados fallidos del emparejador de glob.
///
/// Un estado es el par (segmento del patrón, segmento de la ruta). Su resultado no depende del
/// archivo, solo de esos dos índices, así que "este estado no empareja" se puede reutilizar
/// mientras se resuelve la misma ruta. La generación invalida el memo entre archivos sin
/// tener que relimpiarlo.
struct Memo {
    /// Generación de cada estado (`0` = sin dato).
    marks: Vec<u32>,
    /// Generación actual: un estado está "fallido" si `marks[idx] == cur`.
    cur: u32,
    /// Columnas de la matriz: profundidad de la ruta + 1.
    w: usize,
}

impl Memo {
    fn new() -> Self { Memo { marks: Vec::new(), cur: 0, w: 0 } }

    /// Prepara el memo para una ruta con `d` segmentos de patrón y `l` de ruta.
    fn reset(&mut self, d: usize, l: usize) {
        self.cur = self.cur.wrapping_add(1);
        if self.cur == 0 { self.cur = 1; self.marks.fill(0); }
        self.w = l + 1;
        let need = (d + 1) * self.w;
        if self.marks.len() < need { self.marks.resize(need, 0); }
    }

    #[inline]
    fn failed(&self, i: usize, j: usize) -> bool { self.marks[i * self.w + j] == self.cur }

    #[inline]
    fn mark_failed(&mut self, i: usize, j: usize) { self.marks[i * self.w + j] = self.cur; }
}

// Empareja una ruta con el patrón compilado.
// O(d · l²) en el peor caso, d = segmentos del patrón, l = profundidad de la ruta: la misma
// recursión del matcher anterior, pero memorizando los estados que ya han fallado, de modo que
// el backtracking de `**` no se repite. Antes: O(C(l+k, k)) con k = número de `**`, que crece
// de forma exponencial con los `**` del patrón (peor caso: segundos con 20 k archivos).
// `comps` y `memo` son buffers reutilizados entre archivos: 0 asignaciones por archivo.
fn match_glob(pat: &[Seg], comps: &mut Vec<(u32, u32)>, memo: &mut Memo, p: &VPath) -> bool {
    let bytes = p.as_str().as_bytes();
    fill_comps(bytes, comps);
    memo.reset(pat.len(), comps.len());
    match_rec(pat, &comps[..], bytes, memo, 0, 0)
}

// Recursión del emparejador, con memo de estados fallidos.
fn match_rec(pat: &[Seg], comps: &[(u32, u32)], bytes: &[u8], memo: &mut Memo, i: usize, j: usize) -> bool {
    if memo.failed(i, j) { return false; }
    let l = comps.len();
    let ok = if i == pat.len() {
        j == l
    } else {
        match &pat[i] {
            // `**` consume cero o más segmentos: se prueban todos los puntos de corte, pero los
            // estados ya fallidos se saltan (memo).
            Seg::DoubleStar => {
                let mut found = false;
                for k in j..=l {
                    if match_rec(pat, comps, bytes, memo, i + 1, k) { found = true; break; }
                }
                found
            }
            _ => j < l
                && seg_match(&pat[i], &bytes[comps[j].0 as usize..comps[j].1 as usize])
                && match_rec(pat, comps, bytes, memo, i + 1, j + 1),
        }
    };
    if !ok { memo.mark_failed(i, j); }
    ok
}

// Compara un segmento del patrón con un componente de la ruta.
fn seg_match(seg: &Seg, comp: &[u8]) -> bool {
    match seg {
        Seg::Literal(s) => comp == s.as_bytes(),
        Seg::Wild(s) => match_seg(s.as_bytes(), comp),
        Seg::DoubleStar => unreachable!("`**` se resuelve en la rama `DoubleStar` de `match_rec`"),
    }
}

// Rellena `out` con los rangos de bytes de cada componente de la ruta.
// Equivale a `VPath::components()` sin asignar: reutiliza la capacidad de `out`.
fn fill_comps(s: &[u8], out: &mut Vec<(u32, u32)>) {
    out.clear();
    let mut start = 0usize;
    for (i, &b) in s.iter().enumerate() {
        if b == b'/' {
            if i > start { out.push((start as u32, i as u32)); }
            start = i + 1;
        }
    }
    if start < s.len() { out.push((start as u32, s.len() as u32)); }
}

// Compara un segmento con comodines (`*`, `?`) contra un nombre.
// O(p · s) con p = longitud del patrón del segmento, s = longitud del nombre;
// O(p + s) cuando el segmento tiene un solo `*`.
fn match_seg(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, usize::MAX, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == s[si]) { pi += 1; si += 1; }
        else if pi < p.len() && p[pi] == b'*' { star = pi; mark = si; pi += 1; }
        else if star != usize::MAX { pi = star + 1; mark += 1; si = mark; }
        else { return false; }
    }
    while pi < p.len() && p[pi] == b'*' { pi += 1; }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemFs;
    fn idx() -> TreeIndex {
        let fs = MemFs::with_files([
            ("/assets/tex/a.png", &b"1"[..]), ("/assets/tex/B.PNG", b"22"), ("/assets/audio/hit.ogg", b"333"),
            ("/assets/tex/deep/c.png", b"4"), ("/project.toml", b"5"), ("/README", b"6"),
        ]);
        TreeIndex::build(&fs, &VPath::root()).unwrap()
    }
    fn names(v: Vec<&VPath>) -> Vec<String> { v.into_iter().map(|p| p.to_string()).collect() }

    #[test]
    fn build_and_lookup() {
        let i = idx();
        assert_eq!((i.len(), i.total_bytes()), (6, 1 + 2 + 3 + 1 + 1 + 1));
        assert_eq!(i.dir_count(), 4);
        assert_eq!(i.find_by_ext("PNG").len(), 3);
        assert_eq!(i.find_by_ext(".ogg").len(), 1);
        assert!(i.find_by_ext("xyz").is_empty());
        assert_eq!(names(i.find_by_name("HIT")), ["/assets/audio/hit.ogg"]);
    }
    #[test]
    fn glob_semantics() {
        let i = idx();
        assert_eq!(names(i.glob("assets/tex/*.png")), ["/assets/tex/a.png"]);
        assert_eq!(i.glob("assets/**/*.png").len(), 2);
        assert_eq!(i.glob("**/*.png").len(), 2);
        assert_eq!(i.glob("**").len(), 6);
        assert_eq!(names(i.glob("/project.????")), ["/project.toml"]);
        assert!(i.glob("assets/*.png").is_empty());
        assert!(match_seg(b"*a*b", b"xxaxxb") && !match_seg(b"a*b", b"axxc"));
    }

    /// Oráculo de equivalencia: copia literal del matcher anterior (backtracking con `**`),
    /// conservado solo en tests para comparar `glob` entrada por entrada.
    fn match_segs_old(p: &[&str], s: &[&str]) -> bool {
        match p.split_first() {
            None => s.is_empty(),
            Some((&"**", rest)) => (0..=s.len()).any(|i| match_segs_old(rest, &s[i..])),
            Some((seg, rest)) => !s.is_empty() && match_seg(seg.as_bytes(), s[0].as_bytes()) && match_segs_old(rest, &s[1..]),
        }
    }

    fn glob_old(index: &TreeIndex, pattern: &str) -> Vec<String> {
        let pat: Vec<&str> = pattern.trim_start_matches('/').split('/').collect();
        index.files.keys()
            .filter(|p| { let s: Vec<&str> = p.components().collect(); match_segs_old(&pat, &s) })
            .map(|p| p.to_string())
            .collect()
    }

    #[test]
    fn glob_equivale_al_matcher_anterior() {
        let fs = MemFs::with_files([
            ("/README", &b"1"[..]), ("/project.toml", &b"2"[..]),
            ("/assets/tex/a.png", &b"3"[..]), ("/assets/tex/B.PNG", &b"4"[..]),
            ("/assets/tex/deep/c.png", &b"5"[..]), ("/assets/tex/x.y.png", &b"6"[..]),
            ("/assets/models/hero.fbx", &b"7"[..]), ("/assets/audio/hit.ogg", &b"8"[..]),
            ("/a/b/c/d/e.png", &b"9"[..]),
        ]);
        let i = TreeIndex::build(&fs, &VPath::root()).unwrap();
        for pattern in [
            "*.png", "?.png", "*", "**", "**/*.png", "**/**/*.png", "assets/**",
            "**/tex/**/*.png", "assets/tex/*.png", "a/**/c/**/e.png", "/project.????",
            "assets/*/*", "nomatch/*", "**/?.fbx", "assets/**/*.fbx", "**/x.*",
        ] {
            assert_eq!(names(i.glob(pattern)), glob_old(&i, pattern), "pattern {pattern}");
        }
    }

    #[test]
    fn find_by_name_solo_sobre_el_nombre() {
        let i = idx();
        assert_eq!(names(i.find_by_name("HIT")), ["/assets/audio/hit.ogg"]);
        assert_eq!(names(i.find_by_name("png")), ["/assets/tex/B.PNG", "/assets/tex/a.png", "/assets/tex/deep/c.png"]);
        // "tex" está en el directorio, no en el nombre del archivo: no debe salir.
        assert!(i.find_by_name("tex").is_empty());
        assert!(i.find_by_name("zzz").is_empty());
    }
}
