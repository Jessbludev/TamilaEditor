use crate::types::VerifyReport;
use tamila_format::{Entry, EntryKind, Index};

pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 { v /= 1024.0; i += 1; }
    if i == 0 { format!("{n} B") } else { format!("{v:.1} {}", U[i]) }
}

pub fn mode_string(e: &Entry) -> String {
    let mut s = String::with_capacity(10);
    s.push(if e.kind == EntryKind::Dir { 'd' } else { '-' });
    for shift in [6u32, 3, 0] {
        let m = (e.mode >> shift) & 7;
        s.push(if m & 4 != 0 { 'r' } else { '-' });
        s.push(if m & 2 != 0 { 'w' } else { '-' });
        s.push(if m & 1 != 0 { 'x' } else { '-' });
    }
    s
}

pub fn format_listing(idx: &Index) -> String {
    let mut out = String::new();
    for e in &idx.entries {
        out.push_str(&format!("{} {:>10} {}{}\n", mode_string(e), human_size(e.size), e.path, if e.kind == EntryKind::Dir { "/" } else { "" }));
    }
    out
}

pub fn format_report(r: &VerifyReport) -> String {
    let mut s = format!("{} archivos, {} chunks, {} verificados: {}\n", r.files_checked, r.chunks_checked, human_size(r.bytes_checked), if r.is_ok() { "OK" } else { "CON ERRORES" });
    for p in &r.problems { s.push_str(&format!("  ✗ {}: {}\n", p.path, p.what)); }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MiB");
    }
}
