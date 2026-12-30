# ADR-001: MCP Dual – Material Content Pipeline + Model Context Protocol

**Estado:** Aceptado  
**Fecha:** 2026-10-15  
**Decisores:** Ingeniero Principal + ANDER  

## Contexto

Zigine (v0.16.0, pendiente 0.17.0) es un engine Zig con OOP trait-like → Java-style.  
Actualmente solo dispone de utilidades base (vulkan.h + FastNoiseLite).  

Se necesita:
1. Un pipeline de generación de contenido (texturas, meshes, mundos).
2. Un mecanismo para agentes de IA locales/remotos que reduzca el contexto del Ingeniero Principal.

## Decisión

Se adoptan **dos MCP distintos** con responsabilidades claras:

| Nombre | Significado | Lenguaje | Rol |
|--------|-------------|----------|-----|
| **MCP-Material** | Material Content Pipeline | Zig nativo (`src/gen/`) | Generación procedural de texturas PBR (fase 1: albedo + normal), heightmaps, meshes, export glTF |
| **MCP-AI** | Model Context Protocol | TypeScript (extensión de `mcp-gateway`) | Bridge de agentes. Expone tools de proyecto (snapshot, ADRs, run_generator) sin reescribir el protocolo en Zig |

### Decisiones de alcance (2026-10-15)

- Prioridad texturas: **solo albedo + normal** (rápido, suficiente para validar pipeline).
- Entrega inicial: **CLI + librería** (`zigine-gen`). Panel visual en editor después.
- Bridge AI: reutilizar y extender el `mcp-gateway` existente (OpenRouter + Gemini + stdio/HTTP).
- Comunicación CLI ↔ Bridge: invocación de proceso (`zig build run -- gen ...`) o socket futuro.

## Consecuencias

**Positivas**
- No se reescribe el protocolo MCP (estándar ya maduro en TS).
- El generador aprovecha FastNoiseLite + job pool + SIMD de Zigine.
- Agentes pueden cargar solo SNAPSHOT + ADRs relevantes → contexto del Principal se reduce.
- Evolución independiente: Material en Zig, AI en TS.

**Negativas / Riesgos**
- Dos runtimes (Zig + Node). Mitigación: CLI bien definida + documentación de contratos.
- Dependencia de `mcp-gateway` base. Mitigación: fork/extensión limpia en `mcp-bridge/`.

## Alternativas consideradas

1. Todo en Zig (reimplementar MCP protocol) → descartado (coste alto, mantenimiento del protocolo).
2. Solo Python bridge → descartado (TS ya tiene SDK oficial y el gateway existente).
3. Full PBR desde el día 1 → descartado (prioridad validación rápida).

## Próximos pasos

1. Esqueleto `src/gen/texture/` + trait `GeneratorNode`.
2. CLI `zigine-gen texture --size 256 --seed 42 --out ./out/`.
3. Extender `mcp-bridge` con tools: `get_project_snapshot`, `list_adrs`, `run_texture_generator`.
4. Snapshot v0.
