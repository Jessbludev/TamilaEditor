# tools/kati-scan — puerta de calidad del repositorio

Escáner de caracteres invisibles y metadatos ocultos. Vive en `tools/` porque
es una **utilidad del editor** (la estructura del proyecto lista los escáneres
aquí), pero comparte contrato con la capa de plataforma: su informe es el que
el manifiesto de publicación guarda como digest.

    tools/kati-scan/
      src/scan.zig     pasada nativa (Zig, sin intérprete)
      scanner/*.py     pasada profunda (Python)

## Dos pasadas, un mismo árbol

| Pasada | Dónde | Qué coge |
|---|---|---|
| nativa | `src/scan.zig` | caracteres invisibles, overrides bidi, homógrafos en fuente, mojibake, UTF-8 inválido, symlinks que escapan del árbol |
| profunda | `scanner/` | emoji con tags, metadata de PNG, datos tras `IEND`, estadística LSB en RGBA |

La **regla de mojibake es la misma en las dos** y va sobre codepoints, no sobre
bytes: una regla por bytes marca también caracteres legítimos como U+200B, cuyo
byte inicial es el mismo `0xE2` que abre una secuencia mojibake.

La política (`platform/policy/scan-policy.json`) es lo único que decide qué se
excluye, y las dos pasadas interpretan sus patrones igual: `X/**` cubre X y
todo lo que hay bajo X, `*` no cruza un `/` y `**` sí. Por eso las dos
pasadas cuentan los mismos ficheros.

## Nunca muta las fuentes

`--stage` escribe **copias saneadas** en un directorio aparte; el árbol original
queda intacto. Es una regla, no una opción: la puerta informa, no reescribe.

## Uso

    zig build platform-scan

    python3 tools/kati-scan/scanner/kati_scan.py --root . \
        --policy platform/policy/scan-policy.json --out informe.json

Códigos de salida: 0 limpio, 1 hay hallazgos por encima del umbral, 2 error del
escáner.
