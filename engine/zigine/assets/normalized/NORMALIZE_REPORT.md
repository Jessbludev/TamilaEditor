# Informe de normalización de assets glTF 2.0

**Fecha:** 2026-10-16
**Fuente (intocada):** `/workspace/tools/models2/`
**Destino:** `/workspace/zigine/assets/normalized/`
**Herramientas:** Python 3.11.2 — `normalize_gltf.py` (circulación) y `verify_normalized.py` (verificación)

---

## 0. Resumen ejecutivo

| Asset | Violaciones reales | Cambios aplicados | Ficheros tocados | `.bin` |
|---|---|---|---|---|
| `Ariana_model/Ariana_model.gltf` | 0 | 0 | copiado **byte a byte** | sin tocar |
| `Leticia_model/Leticia_model.gltf` | 0 | 0 | copiado **byte a byte** | sin tocar |
| `chica_estudiante/21.gltf` | 2 | 48 propiedades | 24 samplers + 24 `mimeType` | sin tocar |

Los originales en `/workspace/tools/models2/` **no se modificaron**: MD5 de los 6 ficheros
idénticos antes y después de la operación.

```
eb26743c71fc0982ae14f8c9ebe384b9  Ariana_model.gltf   (antes = después)
5e5acf59bc9819966d30c8d984c22e66  Leticia_model.gltf  (antes = después)
121cb693d7cfc1ffd1df1c90f8be0071  21.gltf             (antes = después)
97d2af0dd56deab56988086d4214a487  Ariana_model.bin    (antes = después)
fb43bb0495224ba887a18575da5cde7f  Leticia_model.bin   (antes = después)
b18e0bba9efc944350e29d3507624ce3  21.bin              (antes = después)
```

---

## 1. `chica_estudiante/21.gltf` — CORREGIDO

Generador original: *Open Asset Import Library (assimp v5.2.a0cab34c)*, formato indentado a 4 espacios.

### 1.1 Violación A — 24 samplers sin filtros (corregida)

El spec glTF 2.0 (`sampler`) exige `magFilter` y `minFilter`. Los 24 samplers eran literalmente `{}`.

```jsonc
// antes
"samplers": [ {}, {}, /* ...24 en total... */ {} ],

// después
"samplers": [
    { "magFilter": 9729, "minFilter": 9987 },   // ×24
],
```

| Propiedad | Valor | Constante | Válido según spec |
|---|---|---|---|
| `magFilter` | 9729 | `LINEAR` | sí (permitidos: 9728, 9729) |
| `minFilter` | 9987 | `LINEAR_MIPMAP_LINEAR` | sí (permitidos: 9728, 9729, 9984–9987) |

**Por qué 9987 no cambia la apariencia** (decisión solicitada, verificada): el formato PNG
**no puede contener una pirámide de mipmaps**, así que estas 24 texturas tienen exactamente
1 nivel. Con `minFilter = 9987` la implificación OpenGL hace clamp a `textureLod 0` y el
resultado es **idéntico** a `minFilter = 9729`. Se cumple tu instrucción y no se altera el render.

Datos reales de las 24 texturas (leídos del IHDR del PNG, no supuestos):

- Resoluciones: `8×8`, `256×256`, `512×512`, `512×1024`, `1024×256`, `1024×512`, `1024×1024`, `2048×2048`
- Profundidad de bits: `8` en las 24 · Tipo de color: `2` (RGB) y `6` (RGBA)
- Payload: mínimo 69 B, máximo 2 454 270 B, total 7 760 902 B

### 1.2 Violación B — 24 imágenes sin `mimeType` (corregida)

El spec exige `mimeType` cuando la imagen va embebida como `data:` URI. No lo traían.

**No se asumió `image/png`: se detectó y se verificó por dos vías independientes.**
El script aborta si ambas no coinciden:

1. El propio prefijo del data URI declara `data:image/png;base64,`.
2. Los primeros bytes **tras decodificar base64** son `89 50 4E 47 0D 0A 1A 0A` (firma PNG) en **24/24**.

Resultado: las 24 quedan con `"mimeType": "image/png"`.

```jsonc
// antes                              // después
{                                    {
  "name": "*23",                       "name": "*23",
  "uri": "data:image/png;base64,…"     "mimeType": "image/png",
}                                      "uri": "data:image/png;base64,…"
                                     }
```

### 1.3 Diff resultante: **+120 líneas / −24 líneas**

`21.gltf`: 10 410 315 B → 10 412 883 B (**+2568 B**, +96 líneas de sampler + 24 de `mimeType`).
Las 24 líneas `{},` sustituidas son las únicas eliminadas. **Cero líneas ajenas al objetivo fueron tocadas.**

### 1.4 Nota técnica: por qué NO se re-serializó el JSON

`json.dumps` **no puede** hacer round-trip de este fichero. El exportador original escribió **67
literales float** con más dígitos que el `repr` mínimo de Python:

```
original: 0.022573085501790048     python: 0.022573085501790047
original: 1.3679143190383912       python: 1.3679143190383911
```

Comprobado: ambos parsean al **mismo double IEEE-754** (`.hex()` idéntico) — es ruido puramente
textual. Re-serializar habría reescrito 67 líneas sin relación con el fallo, destrozando el
requisito de diff mínimo. Por eso `normalize_gltf.py` hace **edición quirúrgica de texto**
(localiza el array con *bracket matching* consciente de cadenas y sustituye sólo los tokens
`{}` de los samplers e inserta las líneas `mimeType`). Ariana y Leticia sí hacen round-trip
exacto con `json.dumps`, pero al no requerir cambios se copiaron literalmente.

---

## 2. `Ariana_model/Ariana_model.gltf` — SIN CAMBIOS

**Verificado, no asumido.** Fichero **byte a byte idéntico al original** (98 169 B, MD5 coincidente).

Contenido: 160 accessors · 189 bufferViews · 7 meshes · 16 materials · 29 textures ·
29 images · 29 samplers · 119 nodes · 7 skins.

### Detectado y comprobado como correcto

- **Los 29 samplers son válidos.** Sólo hay **2 definiciones distintas** repetidas:
  - 27 × `{magFilter: 9729, minFilter: 9729, wrapS: 10497, wrapT: 10497}`
  - 2 × `{magFilter: 9729, minFilter: 9729, wrapS: 33071, wrapT: 33071}`
  - `minFilter = 9729` (`LINEAR`) **está dentro del spec → se dejó tal cual**, según tu instrucción.
  - `wrapS/wrapT` = `10497` (`CLAMP_TO_EDGE`) y `33071` (`MIRRORED_REPEAT`), ambos válidos.
- **Las 29 imágenes son correctas.** Usan `bufferView` (no data URI) y declaran `mimeType`.
  Verifiqué los bytes reales dentro del `.bin`: **29/29 son PNG** y coinciden con el `mimeType`
  declarado. **0 discrepancias.**
- **`KHR_materials_unlit` no es una declaración muerta:** lo usan los **16/16 materiales**.
- **7 bufferViews sin `target`** (índices 182–188) → alimentan los accessors 153–159, que son las
  matrices `inverseBindMatrices` de los 7 skins (`MAT4`, `componentType 5126`). Correcto: no son
  datos de vértices ni índices, y `bufferView.target` es opcional según el spec. Las 29
  bufferViews de imagen tampoco llevan `target`, también correcto.
- Los 36 `bufferView` sin `target` se reparten en 29 de imagen + 7 de skin. **0 anomalías.**

### Observaciones (informadas, **no** modificadas)

- `buffers[0].byteLength = 9 134 592` == tamaño real del `.bin`. Coincide.
- `extensions: {}` es un objeto vacío inocuo.
- 29 samplers para sólo 2 combinaciones distintas: redundante pero perfectamente válido. Deduplicar
  reescribiría los índices de `textures[].sampler`; no aporta nada y no se hizo.

---

## 3. `Leticia_model/Leticia_model.gltf` — SIN CAMBIOS

**Verificado, no asumido.** Fichero **byte a byte idéntico al original** (110 363 B, MD5 coincidente).

Contenido: 161 accessors · 191 bufferViews · 7 meshes · 17 materials · 30 textures ·
30 images · 30 samplers · 181 nodes · 7 skins.

Idéntico veredicto que Ariana:

- **Los 30 samplers son válidos** — 28 × `wrap 10497` y 2 × `wrap 33071`, todos con
  `magFilter = 9729` y `minFilter = 9729`. Dentro de spec → **sin tocar**.
- **Las 30 imágenes son correctas**: `mimeType` declarado == bytes reales, **30/30 PNG, 0 discrepancias**.
- `KHR_materials_unlit` usado por **17/17 materiales** — declaración coherente.
- 7 bufferViews sin `target` (índices 184–190) = `inverseBindMatrices` de los 7 skins. Correcto.
- `buffers[0].byteLength = 8 311 616` == tamaño real. Coincide.

---

## 4. Hallazgos adicionales (**NO** corregidos)

Detectados durante la auditoría, fuera de tu lista. **No los toqué**; la decisión es tuya.

### 4.1 `21.gltf` declara `FB_ngon_encoding` pero no lo usa

```
extensionsUsed: ["KHR_materials_pbrSpecularGlossiness", "FB_ngon_encoding"]
top-level "extensions" key present: False
"FB_ngon_encoding" aparece en el resto del fichero: False
```

- Es una extensión **no estándar / interna de Facebook**, y además está **sin usar**: el fichero **no
  tiene clave `extensions`** de nivel superior y la cadena no reaparece por ninguna otra parte.
- **Por qué no lo arreglé:** `extensionsUsed` es una lista declarativa, no una violación dura del
  schema — el glTF sigue siendo válido. Borrarla no cambia el render, pero si tu pipeline decide
  comportamiento en función de `extensionsUsed` (o si un validador estricto lo marca), el cambio
  podría tener efecto. No es mi decisión tomarla en silencio.
- **Recomendación:** quitar `"FB_ngon_encoding"` de `extensionsUsed` en una pasada aparte, es
  una línea y deja el fichero más limpio para validadores estrictos.

### 4.2 `KHR_materials_pbrSpecularGlossiness` sí se usa — correcto

Los **16/16 materiales** de `21.gltf` llevan esa extensión en `material.extensions`. La
declaración es genuina y coherente. Sin acción.

### 4.3 Aviso: `21.gltf` no tiene mipmaps

Consecuencia directa de haber puesto `minFilter = 9987` en texturas PNG de un solo nivel: es
correcto y no altera nada hoy (§1.1), pero si más adelante se **regeneran** esas texturas con
mipmaps reales (o se convierten a BasisU/KTX2), el `9987` empezará a tener efecto real. Es el
comportamiento deseado, pero conviene saberlo.

---

## 5. Verificación obligatoria — resultado con números

Suite `verify_normalized.py`, **33 comprobaciones, 0 fallos**.

### 5.1 `Ariana_model/Ariana_model.gltf`

| # | Comprobación | Resultado |
|---|---|---|
| 1 | JSON parsea | 98 169 B (orig) = 98 169 B (norm) |
| 2 | Conteos idénticos | accessors=160 bufferViews=189 meshes=7 materials=16 textures=29 images=29 nodes=119 samplers=29 scenes=1 skins=7 |
| 3 | Long. base64 de data URIs | 0 URIs (imágenes vía bufferView) |
| 4 | Decodificados idénticos | 0 B (n/a) |
| 5 | Payloads bit-idénticos | 0 |
| 6 | `byteLength` de imágenes bufferView | 29 imágenes, 5 778 457 B |
| 7 | Samplers con mag+min válidos | 29/29 · mag={9729:29} min={9729:29} |
| 8 | Imágenes con `mimeType` | 29/29 · {'image/png'} |
| 9 | bufferViews dentro del `.bin` | 189 bV · bin=9 134 592 B · declarado=9 134 592 B (coincide) · offset máx=9 134 592 · **fuera de rango=0** |
| 10 | `buffers[].uri` resuelven | `['Ariana_model.bin']` · ausentes=0 |
| 11 | `mimeType` == bytes reales | discrepancias=0 |
| 12 | Fichero vs. fuente | **byte a byte idéntico (0 B cambiados)** |
| 13 | `.bin` vs. fuente | idéntico, 9 134 592 B |

### 5.2 `Leticia_model/Leticia_model.gltf`

| # | Comprobación | Resultado |
|---|---|---|
| 1 | JSON parsea | 110 363 B (orig) = 110 363 B (norm) |
| 2 | Conteos idénticos | accessors=161 bufferViews=191 meshes=7 materials=17 textures=30 images=30 nodes=181 samplers=30 scenes=1 skins=7 |
| 3 | Long. base64 de data URIs | 0 URIs (imágenes vía bufferView) |
| 4 | Decodificados idénticos | 0 B (n/a) |
| 5 | Payloads bit-idénticos | 0 |
| 6 | `byteLength` de imágenes bufferView | 30 imágenes, 4 706 420 B |
| 7 | Samplers con mag+min válidos | 30/30 · mag={9729:30} min={9729:30} |
| 8 | Imágenes con `mimeType` | 30/30 · {'image/png'} |
| 9 | bufferViews dentro del `.bin` | 191 bV · bin=8 311 616 B · declarado=8 311 616 B (coincide) · offset máx=8 311 616 · **fuera de rango=0** |
| 10 | `buffers[].uri` resuelven | `['Leticia_model.bin']` · ausentes=0 |
| 11 | `mimeType` == bytes reales | discrepancias=0 |
| 12 | Fichero vs. fuente | **byte a byte idéntico (0 B cambiados)** |
| 13 | `.bin` vs. fuente | idéntico, 8 311 616 B |

### 5.3 `chica_estudiante/21.gltf`

| # | Comprobación | Resultado |
|---|---|---|
| 1 | JSON parsea | 10 410 315 B → 10 412 883 B |
| 2 | Conteos idénticos | accessors=64 bufferViews=64 meshes=16 materials=16 textures=24 images=24 nodes=17 samplers=24 scenes=1 skins=0 |
| 3 | Long. base64 de data URIs | 24 URIs · mín=114 · máx=3 272 382 · **total=10 348 432** (idéntico al original) |
| 4 | Bytes decodificados idénticos | **total=7 760 902 B** (idéntico al original) |
| 5 | Payloads bit-idénticos | 24/24 — ninguna imagen alterada |
| 6 | Samplers con mag+min válidos | **24/24** · mag={9729:24} min={9987:24} · fuera de spec=0 |
| 7 | Imágenes con `mimeType` | **24/24** · {'image/png'} |
| 8 | bufferViews dentro del `.bin` | 64 bV · bin=2 602 352 B · declarado=2 602 352 B (coincide) · offset máx=2 602 352 · **fuera de rango=0** |
| 9 | `buffers[].uri` resuelven | `['21.bin']` · ausentes=0 |
| 10 | `mimeType` == bytes reales | discrepancias=0 (24/24 firmas PNG) |
| 11 | Índice de refs | `textures[].sampler` 0–23 sobre 24 samplers; `textures[].source` 0–23 sobre 24 imágenes; sin OOR |
| 12 | Delta del fichero | +2568 B · líneas 2507 → 2603 · **120 añadidas / 24 eliminadas** |

---

## 6. Reproducir

```bash
cd /workspace/zigine/assets/normalized

# normalizar (sólo sobre un 21.gltf SIN normalizar; ver nota de seguridad abajo)
python3 normalize_gltf.py chica_estudiante/21.gltf

# verificar los tres assets -> 33 comprobaciones, debe imprimir TOTAL FAILURES: 0
python3 verify_normalized.py
```

**Nota de seguridad (comprobada).** El script **no es idempotente a propósito**: si se vuelve a
lanzar sobre un `21.gltf` ya normalizado, aborta con
`AssertionError: expected 24 empty samplers, found 0` **sin escribir nada**.
Se verificó que el fichero queda byte a byte intacto tras el intento fallido. Es
"fail-safe", no un no-op silencioso: preferible un fallo ruidoso a una doble aplicación que
añadiese un segundo `mimeType`.

---

## 7. Contenido final del directorio

```
/workspace/zigine/assets/normalized/
├── NORMALIZE_REPORT.md          este informe
├── normalize_gltf.py            script de normalización (Python 3)
├── verify_normalized.py         suite de verificación (Python 3)
├── Ariana_model/
│   ├── Ariana_model.gltf        copia byte a byte (sin cambios)
│   └── Ariana_model.bin         copia byte a byte (sin cambios)
├── Leticia_model/
│   ├── Leticia_model.gltf       copia byte a byte (sin cambios)
│   └── Leticia_model.bin        copia byte a byte (sin cambios)
└── chica_estudiante/
    ├── 21.gltf                  NORMALIZADO (24 samplers + 24 mimeType)
    └── 21.bin                   copia byte a byte (sin cambios)
```

Los `.gltf` de Ariana y Leticia siguen apuntando a `Ariana_model.bin` / `Leticia_model.bin`
(ya corregidos previamente); no se ha revertido nada.