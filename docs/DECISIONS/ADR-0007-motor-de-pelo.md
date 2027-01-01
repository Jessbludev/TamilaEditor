# ADR-0007 — Motor de pelo: un core en Rust, un espejo fiel y el cuero como dato

- **Fecha**: 2026-12-31
- **Estado**: aceptada

## Contexto

El generador de pelo se escribio primero fuera del repo, como proyecto autonomous: un
motor en Rust (`hebras/`, 3.987 lineas) y un visor web que traia **su propia copia** de
la misma matematica en TypeScript (998 lineas). La copia no era un espejo: usaba un hash
de 32 bits frente al `splitmix64` del core, otro muestreo de caras, otra rejilla de guias
y otra aritmetica. **Las dos implementaciones generaban pelo distinto**, asi que el pelo
que se veia en el visor no era el que el export producia.

Ademas, el proyecto traia ~10.300 lineas de ruido (auth, base de datos, multiplayer, SSR,
scripts de PWA y marca) y ninguna puerta que detectara la deriva entre las dos copias.

## Decisión

1. **El motor entra en el repo como `tools/hebras`**, crate sin dependencias externas,
   miembro del workspace cargo de `tools/`. `verify.sh` lo recoge solo con
   `cargo test --workspace`.
2. **Se mantiene la segunda implementacion en TypeScript**, pero deja de ser una copia
   aproximada: replica el RNG de 64 bits, la tabla de alias, la rejilla de guias y la
   aritmetica de 32 bits del core.
3. **El cuero pasa a ser dato.** El motor lo escribe (`hebras cuero`) y el visor lo lee.
   Antes cada lado construia la malla con su propia trigonometria (Rust usa libm, V8 usa
   fdlibm) y los senos difieren en el ultimo bit: la tabla de alias se desalineaba y una
   hebra caia en la cara de al lado.
4. **Puerta de paridad obligatoria**: un dorado versionado (`tests/golden/groom.json`) que
   el core genera y el espejo reproduce; un test de Rust falla si el motor cambia sin
   regenerar el dorado, y `artifacts/viewers/hebras/scripts/parity.mjs` mide la desviacion del espejo.
   La tolerancia se fija con la medicion, no con suposiciones.

## Alternativas descartadas

- **Compilar el core a wasm32 para el visor**: se midio y habria dado una sola
  implementacion (70 KB de wasm, paridad con el nativo hasta 1,19e-7). Se descarta porque
  el wasm es monohilo y el visor tendria que pagar en el navegador lo que el motor paga
  en paralelo; ademas anadiria una toolchain (rustup + target wasm) al camino de trabajo.
  **Queda como opcion de futuro**, no como descartada para siempre.
- **Un solo motor y el visor como lector de `.hbg`**: obligaria a que el visor cargara un
  fichero para cada cambio de forma, y el estudio interactivo es el punto del visor.
- **Adoptar los crates `gltf` y `serde_json` del repo**: reduciria el codigo, pero
  `hebras` es el dueno de su formato binario y de su export, y las dependencias zero
  mantienen el core portable y sin superficie de suministro.
- **Reimplementar la trigonometria en ambos lados para que las mallas coincidan bit a bit**:
  mas fragile que hacer el cuero dato, y el scalp procedural es solo el caso de referencia.

## Consecuencias

- El pelo del visor y el del export son el mismo pelo: desviacion maxima medida
  **2,384e-7** (2 ulp de f32) sobre 2.398 valores comparados, con tolerancia fijada en 1e-6.
- El atado de hebra a guias pasa de **O(H·G)** (el visor recorria todas las guias por hebra)
  a **O(H)** con la rejilla espacial que el core ya tenia.
- Anyadir comportamiento al motor obliga a tocar las dos implementaciones; el dorado y la
  puerta lo convierten en fallo de CI, no en sorpresa visual.
- El activo `assets/scalp.json` esta versionado y un test comprueba que coincide con el
  cuero procedural: si el motor cambia la malla, el activo se regenera (`hebras cuero`).

## Condición que revisaría esta decisión

Si la desviacion entre el espejo y el core deja de poder contenerse con una tolerancia
razonable (por ejemplo, si el motor crece y la copia se vuelve inmanejable), o si el
coste de mantener dos implementaciones supera el de compilar el core a wasm32 con un
hilo auxiliar, se revisaria la decision 2.
