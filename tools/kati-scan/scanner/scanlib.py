#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Shared detection library for the kati Unicode/asset scanner.

This module is the hardened core used by kati_scan.py and by the three
standalone scanners (unicode_scanner.py, unicode_scann_emog.py,
unicode_scann_img.py). It is deliberately conservative:

* binary files are detected and skipped, never decoded as text;
* files above the size cap are skipped with a reason, never truncated;
* symlinks are reported, never followed;
* every reported path is relative to the scan root;
* the source tree is never modified. Sanitised output is only ever produced
  as a separate staged copy.
"""

from __future__ import annotations

import os
import re
import unicodedata
from dataclasses import dataclass, field
from typing import Iterable, Iterator, List, Optional, Tuple

SCHEMA = "kati-scan/2"

SEVERITY_BLOCK = "block"
SEVERITY_WARN = "warn"
SEVERITY_INFO = "info"

# Characters that carry no visible glyph but change how text is read or
# rendered: zero width, bidi controls, soft hyphen, BOM, tag characters.
INVISIBLE_CODEPOINTS = {
    0x00AD,  # SOFT HYPHEN
    0x034F,  # COMBINING GRAPHEME JOINER
    0x061C,  # ARABIC LETTER MARK
    0x115F,  # HANGUL CHOSEONG FILLER
    0x1160,  # HANGUL JUNGSEONG FILLER
    0x17B4,  # KHMER VOWEL INHERENT AQ
    0x17B5,  # KHMER VOWEL INHERENT AA
    0x180E,  # MONGOLIAN VOWEL SEPARATOR
    0x200B,  # ZERO WIDTH SPACE
    0x200C,  # ZERO WIDTH NON-JOINER
    0x200D,  # ZERO WIDTH JOINER
    0x200E,  # LEFT-TO-RIGHT MARK
    0x200F,  # RIGHT-TO-LEFT MARK
    0x202A,  # LEFT-TO-RIGHT EMBEDDING
    0x202B,  # RIGHT-TO-LEFT EMBEDDING
    0x202C,  # POP DIRECTIONAL FORMATTING
    0x202D,  # LEFT-TO-RIGHT OVERRIDE
    0x202E,  # RIGHT-TO-LEFT OVERRIDE
    0x2060,  # WORD JOINER
    0x2061,  # FUNCTION APPLICATION
    0x2062,  # INVISIBLE TIMES
    0x2063,  # INVISIBLE SEPARATOR
    0x2064,  # INVISIBLE PLUS
    0x2066,  # LEFT-TO-RIGHT ISOLATE
    0x2067,  # RIGHT-TO-RIGHT ISOLATE
    0x2068,  # FIRST STRONG ISOLATE
    0x2069,  # POP DIRECTIONAL ISOLATE
    0x206A,  # INHIBIT SYMMETRIC SWAPPING
    0x206B,  # ACTIVATE SYMMETRIC SWAPPING
    0x206C,  # INHIBIT ARABIC FORM SHAPING
    0x206D,  # ACTIVATE ARABIC FORM SHAPING
    0x206E,  # NATIONAL DIGIT SHAPES
    0x206F,  # NOMINAL DIGIT SHAPES
    0x3164,  # HANGUL FILLER
    0xFEFF,  # ZERO WIDTH NO-BREAK SPACE / BOM
    0xFFA0,  # HALFWIDTH HANGUL FILLER
}

BIDI_RANGE = ((0x202A, 0x202E), (0x2066, 0x2069))

CYRILLIC_HOMOGLYPHS = {
    "\u0410": "A", "\u0430": "a", "\u0412": "B", "\u0415": "E", "\u0435": "e",
    "\u041a": "K", "\u043a": "k", "\u041c": "M", "\u041d": "H", "\u041e": "O",
    "\u043e": "o", "\u0420": "P", "\u0440": "p", "\u0421": "C", "\u0441": "c",
    "\u0422": "T", "\u0443": "y", "\u0425": "X", "\u0445": "x", "\u0456": "i",
    "\u0406": "I", "\u0458": "j", "\u0408": "J", "\u0455": "s", "\u0405": "S",
    "\u0501": "d", "\u051b": "q", "\u051d": "w",
}

GREEK_HOMOGLYPHS = {
    "\u0391": "A", "\u0392": "B", "\u0395": "E", "\u0396": "Z", "\u0397": "H",
    "\u0399": "I", "\u039a": "K", "\u039c": "M", "\u039d": "N", "\u039f": "O",
    "\u03a1": "P", "\u03a4": "T", "\u03a5": "Y", "\u03a7": "X", "\u03bf": "o",
    "\u03bd": "v", "\u03b9": "i",
}

# Mojibake signatures: UTF-8 bytes that were decoded as cp1252/latin-1.
# The rule works on decoded characters, not on bytes: a byte level rule would
# also flag legitimate characters such as U+200B ZERO WIDTH SPACE, whose lead
# byte is the same 0xE2. The Zig implementation (tools/src/lib/textscan.zig)
# uses exactly the same rule, so both passes agree on what is mojibake.
MOJIBAKE_PATTERNS = [
    re.compile(r"[\u00c2\u00c3][\u0080-\u00bf]"),
    re.compile(r"\u00e2(?:[\u0080-\u009f]|\u20ac)"),
    re.compile(r"\u00f0[\u0090-\u009f]"),
]

REPLACEMENT_CHAR = "\ufffd"

# Tag characters (U+E0000..U+E007F) can smuggle ASCII payloads into emoji.
TAG_RE = re.compile(r"([\U0001F3F4]?[\U000E0000-\U000E007F]+)")

KNOWN_SUBDIVISION_TAGS = {"gbeng", "gbsct", "gbwls"}

# Source-like files: non-ASCII identifiers here are a supply chain risk, so a
# Cyrillic homoglyph is a blocking finding. Prose is only informational.
LATIN_ONLY_EXTENSIONS = {
    ".zig", ".zon", ".c", ".h", ".hpp", ".cpp", ".cc", ".cxx", ".rs", ".py",
    ".sh", ".bash", ".mk", ".make", ".json", ".toml", ".yml", ".yaml", ".cmake",
    ".nix", ".cfg", ".ini", ".txt", ".udf", ".fbs", ".proto",
}

PROSE_EXTENSIONS = {".md", ".rst", ".txt", ".html", ".css", ".js", ".ts"}

BINARY_EXTENSIONS = {
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".bmp", ".tiff", ".pdf",
    ".zip", ".gz", ".bz2", ".xz", ".zst", ".tar", ".7z", ".rar", ".exe", ".dll",
    ".so", ".dylib", ".a", ".o", ".obj", ".lib", ".wasm", ".pbr", ".kab", ".bin",
    ".pyc", ".class", ".jar", ".ttf", ".otf", ".woff", ".woff2", ".mp3", ".wav",
    ".ogg", ".mp4", ".mov", ".avi", ".mkv", ".blend", ".fbx", ".glb", ".gltf",
}

IMAGE_EXTENSIONS = {".png", ".jpg", ".jpeg", ".webp", ".svg"}


@dataclass
class Finding:
    path: str
    line: int = 0
    column: int = 0
    kind: str = ""
    severity: str = SEVERITY_WARN
    codepoint: str = ""
    sample: str = ""
    detail: str = ""

    def to_dict(self) -> dict:
        return {
            "path": self.path,
            "line": self.line,
            "column": self.column,
            "kind": self.kind,
            "severity": self.severity,
            "codepoint": self.codepoint,
            "sample": self.sample,
            "detail": self.detail,
        }


@dataclass
class Skipped:
    path: str
    reason: str

    def to_dict(self) -> dict:
        return {"path": self.path, "reason": self.reason}


@dataclass
class Policy:
    """Scan policy. Loaded from JSON; every field has a safe default."""

    max_file_bytes: int = 4 * 1024 * 1024
    exclude: List[str] = field(default_factory=list)
    binary_extensions: set = field(default_factory=lambda: set(BINARY_EXTENSIONS))
    text_extensions: set = field(default_factory=set)
    homoglyph_policy: str = "latin-only-sources"
    emoji_scan: bool = True
    image_metadata_scan: bool = True
    lsb_statistics: bool = False
    waivers: List[dict] = field(default_factory=list)

    @classmethod
    def from_dict(cls, data: dict) -> "Policy":
        p = cls()
        if not isinstance(data, dict):
            return p
        if isinstance(data.get("max_file_bytes"), int) and data["max_file_bytes"] > 0:
            p.max_file_bytes = data["max_file_bytes"]
        if isinstance(data.get("exclude"), list):
            p.exclude = [str(x) for x in data["exclude"]]
        if isinstance(data.get("text_extensions"), list):
            p.text_extensions = {str(x).lower() for x in data["text_extensions"]}
        if isinstance(data.get("binary_extensions"), list):
            p.binary_extensions = {str(x).lower() for x in data["binary_extensions"]}
        if isinstance(data.get("homoglyph_policy"), str):
            p.homoglyph_policy = data["homoglyph_policy"]
        for key in ("emoji_scan", "image_metadata_scan", "lsb_statistics"):
            if isinstance(data.get(key), bool):
                setattr(p, key, data[key])
        if isinstance(data.get("waivers"), list):
            p.waivers = [w for w in data["waivers"] if isinstance(w, dict)]
        return p

    def is_excluded(self, rel: str) -> bool:
        for pattern in self.exclude:
            if _match(pattern, rel):
                return True
        return False

    def homoglyph_severity(self, rel: str) -> str:
        if self.homoglyph_policy == "off":
            return "off"
        if self.homoglyph_policy == "all":
            return SEVERITY_BLOCK
        ext = os.path.splitext(rel)[1].lower()
        if ext in LATIN_ONLY_EXTENSIONS:
            return SEVERITY_BLOCK
        if ext in PROSE_EXTENSIONS:
            return SEVERITY_INFO
        return SEVERITY_WARN

    def waived(self, finding: Finding) -> bool:
        for w in self.waivers:
            path = str(w.get("path", ""))
            kind = str(w.get("kind", ""))
            if path and not _match(path, finding.path):
                continue
            if kind and kind != finding.kind:
                continue
            return True
        return False


import re
from typing import List


def _match(pattern: str, path: str) -> bool:
    """Match an exclusion pattern against a relative path.

    The rules are the ones the native pass implements in
    platform/lib/textscan.zig, and both passes must agree on them:

      * "X/**" matches X and everything under it;
      * "*" matches a run of characters that does not cross a "/";
      * "**" matches any run of characters, including one with "/";
      * a pattern without wildcards matches an exact path or a directory
        prefix.
    """
    if not pattern:
        return False
    if pattern.endswith("/**"):
        base = pattern[:-3]
        if _glob(base, path):
            return True
        for i, ch in enumerate(path):
            if ch == "/" and _glob(base, path[:i]):
                return True
        return False
    if "*" in pattern:
        return _glob(pattern, path)
    if path == pattern or path.startswith(pattern + "/"):
        return True
    return False


def _glob(pattern: str, path: str) -> bool:
    """Glob match: "*" does not cross a "/", "**" does."""
    regex = re.escape(pattern).replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
    return re.match("^" + regex + "$", path) is not None


def is_binary(data: bytes) -> bool:
    """A NUL byte in the first 8 KiB is the standard binary heuristic."""
    return b"\x00" in data[:8192]


def decode_text(data: bytes) -> Tuple[str, bool]:
    """Decode as UTF-8. Returns (text, had_decode_error)."""
    try:
        return data.decode("utf-8"), False
    except UnicodeDecodeError:
        return data.decode("utf-8", errors="replace"), True


def _is_bidi(cp: int) -> bool:
    for lo, hi in BIDI_RANGE:
        if lo <= cp <= hi:
            return True
    return False


def scan_text(text: str, path: str, policy: Policy) -> List[Finding]:
    """Scan decoded text for hidden characters, homoglyphs and mojibake."""
    findings: List[Finding] = []
    homoglyph_sev = policy.homoglyph_severity(path)

    for line_idx, line in enumerate(text.splitlines(), start=1):
        col = 0
        for ch in line:
            col += 1
            cp = ord(ch)
            cat = unicodedata.category(ch)
            cp_hex = "U+%04X" % cp

            if cp in INVISIBLE_CODEPOINTS or 0xE0000 <= cp <= 0xE007F:
                kind = "BIDI_OVERRIDE" if _is_bidi(cp) else "INVISIBLE_CHAR"
                findings.append(Finding(
                    path=path, line=line_idx, column=col, kind=kind,
                    severity=SEVERITY_BLOCK, codepoint=cp_hex,
                    sample=repr(ch), detail="carácter oculto, de formato o espacio no estándar",
                ))
                continue

            if cat in ("Cc", "Cf", "Co", "Cn") and cp not in (0x09, 0x0A, 0x0D):
                findings.append(Finding(
                    path=path, line=line_idx, column=col, kind="CONTROL_CHAR",
                    severity=SEVERITY_BLOCK, codepoint=cp_hex,
                    sample=repr(ch), detail="carácter de control o formato",
                ))
                continue

            if cat == "Zs" and cp != 0x20:
                findings.append(Finding(
                    path=path, line=line_idx, column=col, kind="EXOTIC_SPACE",
                    severity=SEVERITY_WARN, codepoint=cp_hex,
                    sample=repr(ch), detail="espacio no estándar",
                ))
                continue

            if cp == 0xFFFD:
                findings.append(Finding(
                    path=path, line=line_idx, column=col, kind="MOJIBAKE_REPLACEMENT",
                    severity=SEVERITY_BLOCK, codepoint=cp_hex,
                    sample=repr(ch), detail="bytes UTF-8 inválidos",
                ))
                continue

            if homoglyph_sev != "off":
                if ch in CYRILLIC_HOMOGLYPHS:
                    findings.append(Finding(
                        path=path, line=line_idx, column=col, kind="CYRILLIC_HOMOGLYPH",
                        severity=homoglyph_sev, codepoint=cp_hex, sample=ch,
                        detail="posible homógrafo de '%s'" % CYRILLIC_HOMOGLYPHS[ch],
                    ))
                elif ch in GREEK_HOMOGLYPHS:
                    findings.append(Finding(
                        path=path, line=line_idx, column=col, kind="GREEK_HOMOGLYPH",
                        severity=homoglyph_sev, codepoint=cp_hex, sample=ch,
                        detail="posible homógrafo de '%s'" % GREEK_HOMOGLYPHS[ch],
                    ))

        for pat in MOJIBAKE_PATTERNS:
            for match in pat.finditer(line):
                seq = match.group(0)
                findings.append(Finding(
                    path=path, line=line_idx, column=match.start() + 1,
                    kind="MOJIBAKE_PATTERN", severity=SEVERITY_BLOCK,
                    codepoint=",".join("U+%04X" % ord(c) for c in seq),
                    sample=seq, detail="secuencia de mojibake",
                ))

    return findings


def scan_emoji_tags(text: str, path: str) -> List[Finding]:
    """Detect Unicode tag sequences (ASCII smuggling) next to emoji."""
    findings: List[Finding] = []
    for line_idx, line in enumerate(text.splitlines(), start=1):
        for match in TAG_RE.finditer(line):
            seq = match.group(0)
            decoded = "".join(chr(ord(c) - 0xE0000) for c in seq if 0xE0001 <= ord(c) <= 0xE007E)
            if seq.startswith("\U0001F3F4") and decoded in KNOWN_SUBDIVISION_TAGS:
                continue
            findings.append(Finding(
                path=path, line=line_idx, column=match.start() + 1,
                kind="EMOJI_TAG_SMUGGLING", severity=SEVERITY_BLOCK,
                codepoint=",".join("U+%05X" % ord(c) for c in seq if 0xE0000 <= ord(c) <= 0xE007F),
                sample=repr(decoded or seq),
                detail="secuencia Unicode Tags incrustada en o junto a un emoji",
            ))
    return findings


def repair_mojibake(text: str) -> Optional[str]:
    """Try to undo a cp1252/latin-1 mis-decode.

    Returns the repaired text only when the round trip is clean: no
    replacement characters and strictly fewer mojibake signatures. Never
    guesses beyond that.
    """
    if not text:
        return None
    try:
        repaired = text.encode("cp1252", errors="strict").decode("utf-8", errors="strict")
    except (UnicodeEncodeError, UnicodeDecodeError):
        return None
    if REPLACEMENT_CHAR in repaired:
        return None
    before = sum(len(p.findall(text)) for p in MOJIBAKE_PATTERNS)
    after = sum(len(p.findall(repaired)) for p in MOJIBAKE_PATTERNS)
    if after < before:
        return repaired
    return None


def sanitize_text(text: str, path: str, policy: Policy) -> str:
    """Return a cleaned copy of the text.

    Removes invisible, control and bidi characters. Replaces known
    homoglyphs only in latin-only sources. Repairs mojibake when the
    round trip is provably clean. The original file is never touched.
    """
    homoglyph_sev = policy.homoglyph_severity(path)
    out: List[str] = []
    for ch in text:
        cp = ord(ch)
        cat = unicodedata.category(ch)
        if cp in INVISIBLE_CODEPOINTS or 0xE0000 <= cp <= 0xE007F:
            continue
        if cat in ("Cc", "Cf", "Co", "Cn") and cp not in (0x09, 0x0A, 0x0D):
            continue
        if cat == "Zs" and cp != 0x20:
            out.append(" ")
            continue
        if homoglyph_sev == SEVERITY_BLOCK:
            if ch in CYRILLIC_HOMOGLYPHS:
                out.append(CYRILLIC_HOMOGLYPHS[ch])
                continue
            if ch in GREEK_HOMOGLYPHS:
                out.append(GREEK_HOMOGLYPHS[ch])
                continue
        out.append(ch)
    cleaned = "".join(out)
    repaired = repair_mojibake(cleaned)
    return repaired if repaired is not None else cleaned


def iter_files(root: str, policy: Policy) -> Iterator[Tuple[str, str, int, bool]]:
    """Yield (relpath, abspath, size, is_symlink) for every candidate file.

    Symlinks are reported but never followed. Paths are always relative to
    the root, with forward slashes.
    """
    root = os.path.abspath(root)
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        dirnames.sort()
        filenames.sort()
        rel_dir = os.path.relpath(dirpath, root)
        rel_dir = "" if rel_dir == "." else rel_dir.replace(os.sep, "/")
        if rel_dir and policy.is_excluded(rel_dir):
            dirnames[:] = []
            continue
        for name in filenames:
            rel = (rel_dir + "/" + name) if rel_dir else name
            if policy.is_excluded(rel):
                continue
            abspath = os.path.join(dirpath, name)
            try:
                is_link = os.path.islink(abspath)
                size = os.path.getsize(abspath)
            except OSError:
                continue
            yield rel, abspath, size, is_link


# --------------------------------------------------------------------------
# Image metadata and statistical payload checks
# --------------------------------------------------------------------------

import struct
import zlib
import math


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def scan_png_bytes(path: str, data: bytes, policy: Policy) -> Tuple[List[Finding], dict]:
    """Parse PNG chunks. Returns (findings, rgba statistics)."""
    findings: List[Finding] = []
    stats: dict = {}
    sig = b"\x89PNG\r\n\x1a\n"
    if not data.startswith(sig):
        return findings, stats

    pos = len(sig)
    ihdr = b""
    idat: List[bytes] = []
    seen_iend = False
    while pos + 12 <= len(data):
        length = struct.unpack(">I", data[pos:pos + 4])[0]
        ctype = data[pos + 4:pos + 8].decode("latin1", errors="replace")
        cdata = data[pos + 8:pos + 8 + length]
        pos += 12 + length

        if ctype == "IHDR":
            ihdr = cdata
        elif ctype == "IDAT":
            idat.append(cdata)
        elif ctype in ("tEXt", "zTXt", "iTXt"):
            preview = cdata.replace(b"\x00", b": ").decode("utf-8", errors="replace")[:200]
            findings.append(Finding(
                path=path, kind="PNG_METADATA_" + ctype,
                severity=SEVERITY_WARN, codepoint=ctype, sample=preview,
                detail="metadata textual incrustado en el PNG",
            ))
        elif ctype == "IEND":
            seen_iend = True
            trailing = len(data) - pos
            if trailing > 0:
                findings.append(Finding(
                    path=path, kind="PNG_TRAILING_DATA", severity=SEVERITY_BLOCK,
                    codepoint="AFTER_IEND", sample="%d bytes" % trailing,
                    detail="datos ocultos despues de IEND",
                ))
            break

    if not seen_iend:
        findings.append(Finding(
            path=path, kind="PNG_TRUNCATED", severity=SEVERITY_BLOCK,
            codepoint="NO_IEND", detail="PNG sin cierre IEND",
        ))
        return findings, stats

    if policy.lsb_statistics and ihdr and idat:
        stats = _png_channel_stats(path, ihdr, b"".join(idat), findings)
    return findings, stats


def _png_channel_stats(path: str, ihdr: bytes, idat: bytes, findings: List[Finding]) -> dict:
    """Entropy and LSB statistics per channel. Detects steganographic loads."""
    out: dict = {}
    if len(ihdr) < 13:
        return out
    width, height, bit_depth, color_type = struct.unpack(">IIBB", ihdr[:10])
    if bit_depth != 8 or color_type not in (2, 6):
        return out
    try:
        raw = zlib.decompress(idat)
    except zlib.error:
        findings.append(Finding(
            path=path, kind="PNG_IDAT_ZLIB_ERROR", severity=SEVERITY_WARN,
            codepoint="IDAT", detail="no se pudo descomprimir IDAT",
        ))
        return out

    bpp = 4 if color_type == 6 else 3
    stride = width * bpp
    if len(raw) < height * (1 + stride):
        return out

    channels = {c: bytearray(width * height) for c in "RGBA"}
    prev = bytearray(stride)
    pos = 0
    idx = 0
    for _ in range(height):
        ftype = raw[pos]
        pos += 1
        row = bytearray(raw[pos:pos + stride])
        pos += stride
        for i in range(stride):
            a = row[i - bpp] if i >= bpp else 0
            b = prev[i]
            c = prev[i - bpp] if i >= bpp else 0
            if ftype == 1:
                row[i] = (row[i] + a) & 0xFF
            elif ftype == 2:
                row[i] = (row[i] + b) & 0xFF
            elif ftype == 3:
                row[i] = (row[i] + ((a + b) >> 1)) & 0xFF
            elif ftype == 4:
                row[i] = (row[i] + _paeth(a, b, c)) & 0xFF
        prev = row
        for px in range(width):
            base = px * bpp
            channels["R"][idx] = row[base]
            channels["G"][idx] = row[base + 1]
            channels["B"][idx] = row[base + 2]
            channels["A"][idx] = row[base + 3] if bpp == 4 else 255
            idx += 1

    for name, data in channels.items():
        n = len(data)
        if n == 0:
            continue
        hist = [0] * 256
        lsb_ones = 0
        for b in data:
            hist[b] += 1
            lsb_ones += b & 1
        entropy = 0.0
        for count in hist:
            if count:
                p = count / n
                entropy -= p * math.log2(p)
        chi2 = 0.0
        df = 0
        for k in range(128):
            e0, e1 = hist[2 * k], hist[2 * k + 1]
            expected = (e0 + e1) / 2.0
            if expected >= 5.0:
                chi2 += ((e0 - expected) ** 2 + (e1 - expected) ** 2) / expected
                df += 1
        ratio = lsb_ones / n
        out[name] = {
            "entropy": round(entropy, 4),
            "lsb_one_ratio": round(ratio, 4),
            "pov_chi2": round(chi2, 2),
            "pov_df": df,
        }
        if entropy >= 7.85 and n >= 256:
            findings.append(Finding(
                path=path, kind="PNG_RGBA_HIGH_ENTROPY", severity=SEVERITY_WARN,
                codepoint=name, sample="H=%.2f" % entropy,
                detail="entropia cercana al azar en un canal RGBA",
            ))
        if n >= 1024 and entropy >= 6.5:
            dev = abs(ratio - 0.5)
            low_pov = df >= 20 and chi2 < df * 0.35
            if low_pov or dev >= 0.18:
                findings.append(Finding(
                    path=path, kind="PNG_RGBA_LSB_ANOMALY", severity=SEVERITY_WARN,
                    codepoint=name,
                    sample="H=%.2f,lsb=%.3f,chi2=%.1f/%d" % (entropy, ratio, chi2, df),
                    detail="posible carga LSB o alteracion estadistica del canal",
                ))
    return out
