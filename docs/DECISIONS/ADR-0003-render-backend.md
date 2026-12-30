# ADR-0003 — Render backend: Vulkan con capa Metal, más OpenGL

- **Fecha**: 2026-12-24
- **Estado**: aceptada

## Contexto

Criterio del usuario: *"vulkan y OpenGL, mesa para después, lo que mejor soporte la
mayoría, el manejo fino es prioridad; decisión recomendada: vulkan con capa Metal; target
para ecosistema macOS experimental, Windows y Linux como objetivo ahora"*.

## Decisión

1. **Vulkan** es el backend principal. Encaja con GLFW (ADR-0002), da control fino de
   sincronización y es la ruta con mejor soporte en Windows y Linux.
2. **Capa Metal** (MoltenVK) para el ecosistema macOS, que queda como **experimental**.
3. **OpenGL** se mantiene como segundo backend para el hardware y las máquinas de
   desarrollo sin Vulkan. Implementado tras Vulkan, no en paralelo: el primer objetivo
   es tener **un** backend afinado.
4. **Mesa (Mesa/llvmpipe) para después**: es el camino de validación en máquinas sin GPU
   y en CI, no un objetivo de producto.

## Alternativas descartadas

- **OpenGL como backend principal**: descartado. OpenGL es más fácil de arrancar pero su
  modelo de estado estorba el control fino de sincronización, que es la prioridad
  declarada. Vulkan da ese control sin trampas.
- **Metal nativo en macOS**: descartado por ahora. Sería un tercer backend con una
  superficie de mantenimiento propia; la capa Metal cubre el objetivo experimental.

## Consecuencias

- `core/render/` es un backend Vulkan con una interfaz interna estable; OpenGL entra
  detrás de la misma interfaz.
- El plan de portabilidad de `platform/` necesita toolchains de compilación cruzada para
  Windows y macOS: el SDK de macOS para el link final obliga a un runner macOS para el
  `.dmg`, aunque el binario se pueda compilar desde Linux.
- La validación sin GPU usa Mesa (llvmpipe) en CI.

## Condición que revisaría esta decisión

El soporte de Vulkan en macOS se vuelve nativo y estable, o el hardware objetivo exige
D3D12 en Windows de forma mayoritaria.