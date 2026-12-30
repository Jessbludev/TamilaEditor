# Integración del lenguaje Goose en TamilaEditor Lab y BloodIce

> Proyecto de referencia: <https://github.com/aardappel/goose.git>.
> Decisión de diseño: [ADR-0001](DECISIONS/ADR-0001-goose.md).
> Goose es el lenguaje de programación integrado. No se incorpora un agente externo,
> ACP ni un runtime de agentes.

## 1. Responsabilidad

Goose se integra como lenguaje de primera clase para módulos concretos del editor y
para lógica del juego BloodIce, especialmente herramientas y algoritmos de generación
procedural. No queda limitado a scripts de interfaz ni a control secundario.

Usos previstos:

- Herramientas de generación procedural dentro de TamilaEditor Lab.
- Algoritmos de terreno, biomas, geometría y datos espaciales.
- Lógica de módulos del juego que se beneficie de Goose.
- Herramientas de editor empaquetadas como módulos versionados.

El core y el runtime principal conservan sus responsabilidades actuales en Zig/C++.
Goose se incorpora donde sus propiedades y toolchain aporten valor; no se migra todo
el core por defecto.

## 2. Organización de paquetes

Los módulos Goose se organizan por paquete y responsabilidad. La estructura exacta se
adaptará a las convenciones verificadas del compilador y del repositorio oficial:

```text
editor/modules/
  procedural/
    terrain/
    biome/
    geometry/
  editor_tools/
    asset_tasks/
    scene_ops/

engine/modules/
  gameplay/
  world_generation/
```

Cada paquete debe declarar su punto de entrada, dependencias, versión del compilador,
contratos ABI requeridos y targets admitidos. No se asumirá que todos los módulos tienen
que abrir una ventana propia: la UI de herramientas se aloja en el Tool Workspace y
presenta las vistas específicas de cada módulo.

## 3. Compilación e integración

La ruta inicial del MVP usa el CLI oficial del compilador desde el adaptador Rust
`tools/goose-language` y el Build Orchestrator. El compilador oficial incluye `check`,
`build`, `run`, `fetch`, `version`, `toolchain`, `fmt` y `lsp`; el editor no reimplementa
ninguna de esas funciones. Para diagnóstico se usa `check`; para builds externos se usa
la emisión de C y su depfile:

```bash
goose -o build/goose/<module>.c <module-entry>.goose
```

La emisión de C permite integrar módulos en el mismo artefacto cuando el contrato y el
modelo de ejecución lo permitan. La ejecución interactiva con TinyCC se considera una
vía de iteración opcional y debe validarse contra la versión concreta del compilador.

Antes de fijar comandos y flags definitivos, el adaptador debe detectar la versión real
de Goose y validar sus opciones mediante pruebas de toolchain. No se codificarán
suposiciones de CLI sin esa verificación.

## 4. Frontera ABI y eventos

La frontera Goose↔Tamila se basa en C ABI explícita y contratos versionados.
Los datos que crucen entre componentes deben tener representación C estable. Para el
bus de eventos se mantiene la regla de payloads planos de tamaño fijo, sin punteros ni
slices que transfieran propiedad implícita.

- Los recursos complejos se representan mediante handles estables.
- Los handles incluyen generación para detectar referencias obsoletas.
- Los eventos tienen secuencia monotónica para detectar pérdidas.
- Los buffers y tamaños se declaran explícitamente.
- Ningún módulo Goose obtiene acceso directo al estado privado del core.

El bus SPSC existente es una base para eventos entre subsistemas, pero las funciones
`tamila_goose_event_poll`, `tamila_goose_event_emit` y `tamila_goose_module_state`
deben enlazarse e implementarse antes de declarar la integración funcional.

## 5. Tool Workspace

El panel `Tools` de TamilaEditor Lab ofrece una selección integrada:

- **Goose Language:** paquetes, compilación, diagnósticos y configuración.
- **Procedural:** herramientas de generación de terreno, biomas, geometría y datos.
- **Build & Packaging:** targets, toolchains, compilaciones y exportación.

La selección de una herramienta no debe bloquear el viewport ni robar foco a otros
paneles. El panel se actualiza cuando cambie el estado relevante; el trabajo costoso
se ejecuta fuera del dibujo por frame.

## 6. Estado de implementación

Ya presente en la base recibida:

- Bus de eventos Zig y contratos ABI declarados.
- Guardián de planitud para payloads ABI.
- Shell ImGui/GLFW y paneles dockeables.
- Selector inicial `Tools` con vistas informativas de Goose, Procedural y Build.

Pendiente de implementar y verificar:

- Conectar `tamila-goose` al ciclo de vida del editor mediante worker y C ABI.
- Conectar `tamila-build` a la UI y definir perfiles reales por target/toolchain.
- Descubrimiento y validación de paquetes Goose.
- Cliente JSON-RPC/LSP básico en `tools/goose-language`: framing `Content-Length`, initialize, didOpen/didChange/didClose y shutdown.
- Worker y enrutamiento de `textDocument/publishDiagnostics` hacia el estado/UI del editor.
- Registro de versión del compilador y runtime hash por artefacto.
- Enlace real de las funciones ABI al bus.
- Diagnósticos de compilación y navegación de código Goose.
- Herramientas procedurales funcionales conectadas al motor.
- Pruebas por target y empaquetado multiplataforma.

El selector visual no implica que las funciones anteriores ya estén implementadas.

## 7. Build Orchestrator

`tools/build-orchestrator` introduce `BuildGraph`, `BuildStep` y `Target` (`Desktop`, `Web`, `Android`). Valida identificadores únicos, dependencias, ciclos y compatibilidad de destino; produce un orden topológico estable y ejecuta cada programa con `argv` explícito, sin shell. Cada paso puede declarar artefactos requeridos, que se validan tras la ejecución.

La crate todavía no contiene perfiles de toolchain ni comandos concretos de empaquetado: deben declararse por plataforma cuando se integren SDKs y rutas verificadas. La ejecución secuencial es intencional en esta fase; el paralelismo se añadirá solo cuando el grafo y las salidas permitan garantizar ausencia de carreras.
