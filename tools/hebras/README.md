# Hebras

Motor de groom capilar. La unidad que se simula es la **guia**, no la hebra.
Es el mismo reparto de coste que usan XGen, Yeti y el pelo de Houdini en cine:
unas pocas curvas se peinan y se mueven; el millon se interpola.

El motor vive en Rust, sin dependencias externas, y lo usa el visor web de
`artifacts/viewers/hebras/` a traves de un espejo en TypeScript que esta **verificado** contra
un dorado versionado (`tests/golden/groom.json`).

## Coste

| Operacion | Orden | Que toca en memoria |
| --- | --- | --- |
| Muestrear raices | O(H) | tabla de alias del cuero, construida en O(caras) |
| Atar hebra a 2 guias | O(1) esperado | rejilla espacial de las raices de guia |
| Deformar | O(G · 6) | solo los puntos de control de las guias |
| Evaluar una hebra | O(segmentos) | nada persistente; el buffer lo presta quien dibuja |
| Guardar | O(G + H) | **32 bytes por hebra**, alineados para `mmap` |

Una malla ingenua de la misma cantidad (cinta de 8 segmentos) pesa mas de
un orden de magnitud y, si se simulara, el coste pasaria a O(H).

El bucle de evaluacion no reserva memoria: Catmull-Rom de las dos guias,
mezcla, marco local del cuero, splay, frizz y un rizo por transporte
paralelo. Aritmetica y un seno. Sin indireccion por hebra mas alla del
registro de 32 bytes, que entra en media linea de cache.

## Capas

El aspecto esponjoso no sale de una textura. Sale de tres poblaciones
que comparten las mismas guias:

- subpelo, corto y prieto, la mayor parte del volumen
- cubierta, mas larga, mechon a medio apretar
- sueltos, pocos, casi sin clump, con mas frizz en la punta

El apriete del grupo se afloja con `u²` hacia la punta. Eso es el fluff:
la raiz obedece al mechon y la punta se abre.

## Movimiento de grupo

Cada grupo tiene una fase. Con el cierre de grupo alto, todas sus guias
comparten fase de viento y la misma direccion. Las hebras no tienen
estado dinamico: al evaluarse leen las guias ya deformadas. Bajar la
rigidez obedece a la curva; subirla devuelve el reposo.

En el GLB, cada grupo es ademas una cadena de cuatro articulaciones
`VRMC_springBone` (VRM 1.0). La malla de cintas va esqueletizada a esa
cadena. El reposo coincide con el groom; un visor con muelles puede
mover el mechon sin tocar la tabla de millones.

## Archivos

`HEBRAS1` (`.hbg`) esta pensado para mapearse. La tabla de hebras queda
alineada a 4 bytes y se puede leer como un slice sin copiar:

```
hebras banco   --hebras 1000000 --guias 160
hebras generar --hebras 1000000 --glb pelo.glb --cintas 8000
hebras importar --entrada personaje.vrm --malla Head --hebras 500000 --glb pelo.glb
hebras cuero   --salida assets/scalp.json
hebras sello   --cuero assets/scalp.json --salida tests/golden/groom.json
hebras vectores
```

El `.glb` es glTF 2.0:

- material PBR metalico-rugosidad, sin textura obligatoria
- color de vertice (raiz mas oscura, punta mas clara)
- `KHR_materials_anisotropy` alineada con la UV a lo largo de la fibra
- extension `SF_hair_groom` con el binario canonico
- si el origen trae `VRMC_vrm`, se conserva

La malla de cintas es un nivel de detalle. No es el groom.

## El cuero es dato

El motor escribe el cuero (`hebras cuero`) y el visor lo lee. Antes cada
lado lo construia con su propia trigonometria (Rust usa libm, el navegador
usa fdlibm) y los senos difieren en el ultimo bit: la tabla de alias se
desalineaba y una hebra caia en la cara de al lado. Con el cuero como dato,
los dos lados muestrean exactamente las mismas caras.

Un test comprueba que `assets/scalp.json` es el mismo cuero que genera el
motor; si cambia, hay que regenerarlo.

## La puerta de paridad

El visor tiene su propia copia de la matematica (TypeScript). Para que no
sea una copia *parecida*, el espejo replica el RNG de 64 bits (`splitmix64`),
la tabla de alias, la rejilla de guias y la aritmetica de 32 bits del core.

- `tests/golden/groom.json` es el dorado: lo genera el motor y esta versionado.
  Un test de Rust falla si el motor cambia sin regenerarlo.
- `artifacts/viewers/hebras/scripts/parity.mjs` mide la desviacion del espejo contra el dorado.
  Devolucion maxima medida el 2026-12-31: **2,384e-7** (2 ulp de f32) sobre
  2.398 valores; la tolerancia fijada es 1e-6.
- `artifacts/viewers/hebras/scripts/diag.mjs` dice que campo concreto difiere, para cuando algo
  se mueve.

CI ejecuta la puerta: si el espejo se queda atras, falla el build.

## PBR

Con o sin mapa. El material lleva metalicidad baja, rugosidad media y
anisotropia a lo largo de la hebra. El color es procedural (mezcla de
eumelanina mas oclusion en la raiz). Un mapa de densidad o de flujo
puede sustituir al muestreo uniforme mas adelante: el formato ya guarda
la cara y la coordenada baricentrica de cada raiz.
