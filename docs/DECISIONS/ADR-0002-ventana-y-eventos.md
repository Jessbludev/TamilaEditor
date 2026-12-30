# ADR-0002 — Ventana, eventos y ausencia de procesos separados

- **Fecha**: 2026-12-24
- **Estado**: aceptada

## Contexto

Criterio del usuario: *"utiliza el mejor render con buena sincronía en Zig, el sistema de
eventos debe ser limpio y no debe forzar a un cambio de diseño de procesos paralelos más
adelante, se debe evitar la ida y vuelta entre APIs, procesos independientes, ajuste de
punteros a mano que evite corrupción"*.

Cuatro restricciones, una sola palabra clave: **todo en el mismo espacio de direcciones**.

## Decisión

1. **Un solo proceso.** El core, el editor, el render y los módulos Goose viven en el
   mismo proceso. No hay worker processes, no hay IPC, no hay serialización de payloads.
2. **Ventana y eventos: GLFW.** Es el emparejamiento canónico con Vulkan, expone una API
   C que Zig consume directamente (sin wrapper de C++), y su modelo de callbacks encaja
   con un bus SPSC de una sola cola.
3. **Los eventos cruzan como datos planos, nunca como punteros.** `core/event/bus.zig`:
   payload de tamaño fijo, copiable con memcpy; las referencias a entidades son
   *handles* (índice + generación), de modo que un handle obsoleto **se detecta** en vez
   de corromper memoria.
4. **Paralelismo por hilos, no por procesos**, y solo cuando el presupuesto lo exija. El
   patrón de referencia es el de Goose: hilos sin memoria compartida, valores planos por
   colas tipadas.

## Alternativas descartadas

- **SDL3 GPU**: quedó sobre la mesa porque `estructura.txt` lo mencionaba para el render.
  Se descartó para la *ventana* porque GLFW es más ligero, tiene el camino a Vulkan ya
  probado y evita mantener dos sistemas de eventos. Si el render acaba siendo SDL3 GPU,
  esta decisión se revisa (ver ADR-0003).
- **Proceso separado para el render o para los módulos**: descartado. Introduce ida y
  vuelta, obliga a serializar y a ajustar punteros a mano — exactamente lo que se quiere
  evitar. Con el trabajo en un solo proceso, añadir procesos después **es** un rediseño.

## Consecuencias

- El bus de eventos (`core/event/bus.zig`) es la única vía de comunicación entre el core,
  el editor y los módulos. Ya está implementado y con 5 tests en verde, incluido el caso
  SPSC con hilo productor y consumidor.
- El orden de eventos queda garantizado por una secuencia global monotónica: un hueco
  delata una pérdida.
- La sincronización con el renderer es por *fences* y semáforos de Vulkan, no por
  sincronización manual de punteros.

## Condición que revisaría esta decisión

El render necesita un proceso separado por aislamiento de fallos o por un driver que lo
imponga; o la ventana pasa a ser otra tecnología (Wayland nativo, por ejemplo).