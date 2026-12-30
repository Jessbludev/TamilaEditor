# Carpeta `agentes/`

Registro de decisiones y acciones tomadas por el agente (skill `aaa-3d-engineer`).
El ledger canónico vive en `docs/eng/`; esta carpeta es el workspace del
agente activo: bitácora de la sesión actual, hipótesis, mediciones y ADRs que
se generen durante el trabajo.

## Convención

- `BITACORA.md` — registro cronológico de esta sesión, formato `LOG/YYYY-MM.md`.
- `HIPOTESIS.md` — lista ordenada por ROI antes de tocar código.
- `MEDICIONES.md` — antes/después de cada cambio, con comando reproducible.
- `ADR/` — decisiones arquitectónicas (continúa la numeración de `docs/eng/DECISIONS/`).
- `DECISIONES_PENDIENTES.md` — lo que se difiere y por qué.

## Origen

El skill vive en `.agent/SKILL.md`. El ledger canónico en `docs/eng/{MAP.md,
LOG/, DECISIONS/, DEBT.md}`. Esta carpeta es un puente entre ambos: el
agente trabaja aquí y, al cerrar, actualiza el ledger canónico.
