# ADR-0001 — Goose como lenguaje integrado para herramientas y lógica procedural

- **Fecha**: 2026-12-29 (revisión de la decisión original del 2026-12-24)
- **Estado**: aceptada con implementación incremental
- **Proyecto**: <https://github.com/aardappel/goose.git>

## Contexto

TamilaEditor Lab necesita un lenguaje integrado para herramientas concretas del editor
y para partes seleccionadas de la lógica de BloodIce. Goose aporta un modelo de lenguaje
de sistemas y una ruta de interoperabilidad con C que permite integrarlo en la toolchain
existente Zig/C/C++.

La base ya contiene un bus de eventos Zig y contratos C ABI planos. Estos contratos son
infraestructura de interoperabilidad; no restringen Goose a ser únicamente un lenguaje
de control ni convierten el proyecto en una integración de agentes.

## Decisión

Goose se integra como lenguaje de programación del ecosistema Tamila/BloodIce para:

- Herramientas del editor.
- Generación procedural de terreno, biomas, geometría y datos espaciales.
- Módulos seleccionados de lógica del juego.

Zig conserva el core y el shell del editor. C/C++ conserva las fronteras y componentes
nativos existentes. Goose se utiliza en módulos donde su modelo y toolchain sean
adecuados, sin migración global del core.

El compilador oficial se invoca mediante el adaptador Rust `tools/goose-language` y el
Build Orchestrator. Se priorizan `goose check --offline`, `goose --version`, la emisión
C con `--depfile` y el servidor `goose lsp`. La salida C se integra en builds nativos
solo con el runtime Goose compatible y contratos ABI verificados. No se requiere ACP
ni un agente externo.

## Interoperabilidad

- Frontera C ABI explícita y versionada.
- Payloads de eventos planos, de tamaño fijo y sin punteros.
- Handles para referenciar recursos administrados por el core.
- Secuencias de eventos para detectar pérdidas.
- Sin acceso directo al estado privado de otros subsistemas.

## Alternativas descartadas

- **Goose como reemplazo completo del core:** no se adopta una migración global; el core
  Zig existente se conserva y Goose se introduce por módulos.
- **Goose limitado a scripts de UI/control:** descartado porque el alcance aprobado
  incluye herramientas procedurales y lógica de juego.
- **Agente Block Goose / ACP:** fuera de alcance; no es el lenguaje seleccionado.
- **Proceso independiente obligatorio por módulo:** descartado para la ruta inicial;
  se prefiere integración nativa en el mismo build cuando sea técnicamente viable.

## Consecuencias

- TamilaEditor Lab administra el compilador, paquetes, diagnósticos y targets Goose.
- El Tool Workspace expone Goose Language, Procedural y Build & Packaging.
- El Build Orchestrator debe detectar la versión del compilador, runtime hash, toolchain y flags.
- El adaptador no debe invocar comandos mediante shell ni permitir que rutas/argumentos se interpolen en una cadena de comandos.
- La compatibilidad de cada módulo se valida por plataforma.
- El bus y la C ABI existentes se implementan y prueban antes de declarar integración
  de ejecución completa.

## Condiciones de revisión

Revisar esta decisión si la evolución del compilador, la ABI o el modelo de paquetes
impide mantener builds reproducibles o una integración segura con el runtime.
