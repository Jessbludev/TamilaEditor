#!/usr/bin/env python3
"""
Normaliza 21.gltf (chica_estudiante) repairing two glTF 2.0 spec violations:

  1. All 24 samplers are empty objects `{}` -> missing the REQUIRED
     magFilter and minFilter properties.
  2. All 24 images are `data:` URIs without the REQUIRED mimeType.

Design note: the edits are SURGICAL TEXT EDITS, not a full JSON re-serialisation.
`json.dumps` cannot round-trip this file: 67 float literals are written by the
original exporter with a longer repr than Python's shortest-round-trip repr
(e.g. 0.022573085501790048 vs 0.022573085501790047). Both parse to the exact
same IEEE-754 double, but re-serialising would rewrite 67 unrelated lines and
destroy the "minimal, readable diff" requirement. Everything outside the two
targeted regions stays byte-identical.

Usage: python3 normalize_gltf.py <path-to-21.gltf>
"""
import base64
import json
import sys

# glTF 2.0 spec, allowed sampler filter enums.
VALID_MAG = {9728: "NEAREST", 9729: "LINEAR"}
VALID_MIN = {
    9728: "NEAREST_MIPMAP_NEAREST",
    9729: "LINEAR",
    9984: "NEAREST_MIPMAP_NEAREST",
    9985: "LINEAR_MIPMAP_NEAREST",
    9986: "NEAREST_MIPMAP_LINEAR",
    9987: "LINEAR_MIPMAP_LINEAR",
}

MAG_FILTER = 9729  # LINEAR
MIN_FILTER = 9987  # LINEAR_MIPMAP_LINEAR

# Magic-byte signatures, used to VERIFY the data URI's declared media type
# instead of trusting it.
MAGIC = [
    (b"\x89PNG\r\n\x1a\n", "image/png"),
    (b"\xff\xd8\xff", "image/jpeg"),
    (b"GIF87a", "image/gif"),
    (b"GIF89a", "image/gif"),
    (b"\xabKTX 20\xbb\r\n\x1a\n", "image/ktx2"),
]


def sniff_mime(payload: bytes) -> str:
    for sig, mime in MAGIC:
        if payload.startswith(sig):
            return mime
    raise SystemExit(f"UNKNOWN image signature: {payload[:16].hex()}")


def find_array_span(text: str, key: str):
    """Return (start, end) char offsets of the array value of top-level `key`,
    using string-aware bracket matching."""
    marker = f'"{key}"'
    k = text.index(marker)
    lb = text.index("[", text.index(":", k) + 1)
    depth = 0
    in_str = False
    esc = False
    for i in range(lb, len(text)):
        c = text[i]
        if in_str:
            if esc:
                esc = False
            elif c == "\\":
                esc = True
            elif c == '"':
                in_str = False
            continue
        if c == '"':
            in_str = True
        elif c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                return lb, i + 1
    raise SystemExit(f"unterminated array for {key}")


def main(path: str) -> None:
    with open(path, encoding="utf-8") as fh:
        text = fh.read()
    original = text

    # ---------- fix 1: samplers ----------
    s0, s1 = find_array_span(text, "samplers")
    body = text[s0:s1]
    n_empty = body.count("{}")
    assert n_empty == 24, f"expected 24 empty samplers, found {n_empty}"
    new_body = body.replace(
        "{}",
        '{\n'
        f'            "magFilter": {MAG_FILTER},\n'
        f'            "minFilter": {MIN_FILTER}\n'
        "        }",
    )
    text = text[:s0] + new_body + text[s1:]

    # ---------- fix 2: image mimeType ----------
    i0, i1 = find_array_span(text, "images")
    img_block = text[i0:i1]
    lines = img_block.split("\n")

    out = []
    n_fixed = 0
    pending_uri = False
    for line in lines:
        stripped = line.strip()
        if pending_uri and stripped.startswith('"uri": "data:'):
            # Extract the media type declared by the data URI itself...
            uri = stripped[len('"uri": "') :].rstrip('",')
            header, _, b64 = uri.partition(",")
            assert header.startswith("data:"), header
            declared = header[len("data:") :].split(";")[0]
            assert ";base64" in header, "data URI is not base64 encoded"
            # ...then verify it against the real decoded bytes.
            actual = sniff_mime(base64.b64decode(b64))
            assert declared == actual, f"mime mismatch: uri={declared} bytes={actual}"
            indent = line[: len(line) - len(line.lstrip())]
            out.append(f'{indent}"mimeType": "{actual}",')
            pending_uri = False
            n_fixed += 1
        elif stripped.startswith('"name":'):
            pending_uri = True
        out.append(line)

    assert n_fixed == 24, f"expected 24 images fixed, got {n_fixed}"
    text = text[:i0] + "\n".join(out) + text[i1:]

    # ---------- sanity: must still parse, and only the 2 areas may differ ----------
    before = json.loads(original)
    after = json.loads(text)

    for key in ("accessors", "bufferViews", "meshes", "materials",
                "textures", "images", "nodes", "samplers"):
        assert len(before[key]) == len(after[key]), f"{key} count changed"

    # every base64 payload must be bit-identical
    for a, b in zip(before["images"], after["images"]):
        assert a["uri"] == b["uri"], "base64 payload changed!"
        assert len(base64.b64decode(a["uri"].split(",", 1)[1])) == \
               len(base64.b64decode(b["uri"].split(",", 1)[1])), "decoded size changed"

    for s in after["samplers"]:
        assert s["magFilter"] in VALID_MAG and s["minFilter"] in VALID_MIN, s
    for im in after["images"]:
        assert im["mimeType"] == "image/png", im

    with open(path, "w", encoding="utf-8") as fh:
        fh.write(text)

    print(f"OK {path}: 24 samplers -> magFilter={MAG_FILTER} "
          f"({VALID_MAG[MAG_FILTER]}), minFilter={MIN_FILTER} "
          f"({VALID_MIN[MIN_FILTER]}); 24 images -> mimeType=image/png")


if __name__ == "__main__":
    main(sys.argv[1])