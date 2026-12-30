---
name: tamila-bigo
description: |
  Audita y aplica notación Big-O a las funciones y algoritmos del TamilaEditor Lab
  (core en Zig, paquetes en Rust, ShaderForge en C++) para que toda ruta caliente tenga
  complejidad declarada, medida y acotada. Úsala al escribir o modificar una función
  que pueda acabar en un hot path (render, timeline, animación, físicas, audio,
  importación de assets, VFS/packaging, protocolo/MCP), al auditar un módulo buscando
  O(n²), asignaciones dentro de bucles o reordenamientos por frame, o cuando pidan
  "notación Big O", "complejidad", "cuánto escala esto", "optimiza esta función",
  "hot path", "frame budget" o "revisión de rendimiento" en este proyecto. NO la uses
  para documentar APIs sin coste, para métricas de negocio, ni para código de un solo
  uso fuera de la ruta de ejecución del editor.
---

# Big-O para el TamilaEditor Lab

## Inputs to collect

Fija estos cuatro antes de tocar código. Si el contexto ya los aporta (MAP.md, el
presupuesto del modo, el enunciado de la tarea), no preguntes: dilos en una línea y sigue.

- **Presupuesto del modo** — fps objetivo (30/60/120) y de ahí los ms por frame. Sin esto, "optimizar" no tiene criterio de éxito.
- **Ruta de ejecución** — ¿la función corre por frame, por interacción de UI, o una sola vez (importación, bake, indexado)? La misma complejidad es aceptable en un cold path y inaceptable en un hot path.
- **Volumen N** — con qué tamaño real de datos se ejecuta (partículas, nodos, clips, assets, paquetes). Un O(1) cambia de significado cuando N crece.
- **Plataforma** — el presupuesto se define en la máquina del usuario, no en la de desarrollo.

## Procedure

### 1. Localiza por el mapa, no por el repositorio
Lee MAP.md (o docs/eng/MAP.md) primero: archivo, responsabilidad, dueño, presupuesto,
invariante. Después navega por símbolo o ruta, no volcando el árbol. Tres archivos por
tarea; si necesitas más, el mapa está incompleto → regístralo como trabajo nuevo en vez
de leer el repo entero.

Motivo: reconstruir el mapa leyendo todo el repo cuesta más que el arreglo que motiva la tarea.

Si el mapa no existe o está obsoleto, reconstruye el mínimo (archivo → responsabilidad →
dueño → presupuesto) como parte del trabajo: es la inversión que evita todo lo demás.

### 2. Decide si la función "requiere optimización"
Aplica references/criteria.md (presupuesto por subsistema + señales estructurales). Ojo: la
función que el usuario señala puede no ser la culpable — mide la ruta completa antes de
tocarla, y registra el coste en sus tres dimensiones (instrucciones, asignaciones, I/O).
Tres desenlaces:

- **Hot path dentro de presupuesto** → anota la complejidad y registra. Documentar no es optimizar.
- **Hot path fuera de presupuesto** → es trabajo de optimización real: sigue el ciclo completo.
- **Cold path** → anota la complejidad y deja constancia de por qué no se optimiza (indexar 20 k assets una vez no justifica un trie). Pasa al paso 6.

### 3. Mide antes de tocar
Micro-bench de la función aislada con N representativo: p50 y p95/p99, no solo media. En el editor manda el p99 (un p99 de 31 ms en una escena de 16.6 es latencia de input aunque la media sea 11).

Escribe el número aunque sea malo. "Optimizar" sin antes/después es una opinión, no un resultado.

### 4. Anota la complejidad con la convención del proyecto
Formato exacto en references/conventions.md: bloque "BIG O por frame:" en la cabecera del
módulo y una línea O(...) por función. Si el módulo ya tiene cabecera, añade solo la línea
que falta.

### 5. Elige la transformación de menor coste de comprobación
Del catálogo references/patterns.md. Para cada candidata: qué Big-O compra, qué constante
introduce y qué rompe (orden estable, streaming, invalidación de iteradores). Ordena por
(ganancia estimada)/(coste de comprobación), aplica una, vuelve a medir y solo entonces
elige la siguiente: el perfil se deforma con cada cambio y la hipótesis #2 rara vez
sobrevive intacta a la #1.

### 6. Verifica que compila y que la equivalencia se mantiene
Un cambio de complejidad que altera el resultado es un bug, no una optimización. Test de
equivalencia (mismo input → mismo output que la versión anterior) antes de darlo por bueno.

Y antes que eso: **que compile**. Un parche revisado a ojo y nunca compilado se rompe por
detalles que no se ven leyendo (una palabra reservada del lenguaje, una firma cambiada, un
trait que no implementa). Si no hay toolchain en la máquina, dilo y entrega el parche marked
como no compilado: es una diferencia entre "propuesto" y "verificado".

### 7. Registra
- docs/BIGO.md: una fila por operación cuyo Big-O cambió, con el formato de tabla existente.
- Una línea de log en `docs/LOG/YYYY-MM.md` con el formato: - [YYYY-MM-DD] <sistema> | <qué> | <por qué> | <antes→después> | <resultado>
- Si cambió un presupuesto o una responsabilidad → actualiza MAP.md.

## Output contract

1. **Tabla de complejidad** — una fila por función tocada: función | archivo:línea | O(antes) | O(ahora) | ms antes→después | veredicto.
2. **Diff** de los cambios de código, con la anotación de complejidad en cada función modificada.
3. **Medición** — números reales con N y plataforma. Si no mediste, la columna de ms dice "hipótesis", no un número inventado.
4. **Registro** — la fila en docs/BIGO.md y la línea de log.

No entregues una lista de sugerencias sin aplicar: o la función queda anotada y medida, o
dices explícitamente que queda pendiente y por qué. Una lista de veinte ideas sin código
es el modo de fallo más habitual de esta tarea.

## Failure handling

- **No hay micro-bench o no reproduces** → instrumenta primero y entrega el procedimiento de captura y qué señal mirar. Rellenar con estimaciones inventadas es peor que no responder.
- **El problema es el presupuesto, no el código** → el contenido pedido no cabe en los ms disponibles. Da el coste en ms y escala a diseño de contenido o modos de calidad; el trabajo correcto no es micro-optimizar.
- **El hot path está dentro de una librería de terceros** → anota la complejidad, propaga el coste al borde (caché, batching) y déjalo como deuda explícita.
- **Conflicto diseño vs. performance** → no lo resuelvas por tu cuenta: presenta el coste en ms y las dos salidas, y deja que se decida.
- **La función es O(1) y lo seguirá siendo** → anótala y sigue. Rellenar el registro de O(1) triviales lo vuelve ilegible para quien lo lea después.

## Relación con otras skills

- aaa-3d-engineer: presupuesto de frame, LOD, overdraw, calidad visual. Esta skill: complejidad algorítmica y coste por operación. Cuando apliquen las dos, primero el presupuesto (aaa), después la complejidad (esta).
- El log mensual y los ADR se gestionan con ledger.js de aaa-3d-engineer si está disponible; si no, una línea con el formato del paso 7.

## References

| Necesitas | Lee |
|---|---|
| Formato exacto de cabecera, línea por función, docs/BIGO.md y línea de log | references/conventions.md |
| Qué cuenta como "requiere optimización" y presupuestos por subsistema | references/criteria.md |
| Catálogo de transformaciones Big-O con su riesgo | references/patterns.md |
| Cómo medir en Zig 0.17, Rust y C++ sin que el compilador se coma el código medido | references/measurement.md |
| Dos casos reales del proyecto resueltos de principio a fin | references/worked-example.md |

Barrido automático de funciones sin anotar y de patrones sospechosos:

    node .skills/tamila-bigo/scripts/bigo-scan.mjs --root <repo> --mode all