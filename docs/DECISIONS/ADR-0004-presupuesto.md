# ADR-0004 — Presupuesto de frame: 60 fps ahora

- **Fecha**: 2026-12-24
- **Estado**: aceptada

## Contexto

Criterio del usuario: *"60 fps ahora, 90 o 120 cuando el detalle sea requisito técnico"*.

## Decisión

El presupuesto por defecto del editor es **60 fps = 16,67 ms por frame**.

Los presupuestos derivados (ver `references/criteria.md` de la skill `tamila-bigo`):

| Subsistema | Presupuesto a 60 fps |
|---|---|
| Viewport / render | ≤ 6 ms |
| Paneles ImGui (frame completo) | ≤ 4 ms |
| Timeline y curvas | O(1) por cambio de playhead |
| Físicas (paso fijo) | 16,67 ms a 60 Hz |
| Búsqueda en el navegador de assets | < 16 ms (1 frame) |

**90 y 120 fps no son objetivos ahora.** Cuando el detalle de una escena concreta los
exija, el presupuesto se recalcula para ese modo (90 fps = 11,1 ms; 120 fps = 8,33 ms) y
se documenta como un modo de calidad con su propia tabla, no como un ajuste global.

## Alternativas descartadas

- **120 fps por defecto**: descartado. Obliga a un presupuesto de 8,33 ms en un editor que
  todavía tiene que validar sus propios paneles; el presupuesto de 60 fps deja margen
  para medir antes de tighten.
- **Presupuesto variable por máquina**: descartado por ahora. El presupuesto se define
  una vez y se aplica igual a todas las máquinas: medir en la caja más lenta del rango
  es la regla.

## Consecuencias

- Los presupuestos de la tabla de `criteria.md` son los de referencia.
- El panel Profiler del editor muestra el presupuesto activo y el p50/p99 medidos, que es
  de donde sale la evidencia para revertir este ADR.

## Condición que revisaría esta decisión

La mediana del frame time del editor en la máquina de referencia se sitúa por debajo de
8 ms con margen; o el requisito de detalle de un proyecto concreto exige 90/120 fps de
forma sostenida.