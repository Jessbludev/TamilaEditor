# tamila-build

`BuildGraph` conserva planificación DAG y ejecución simple. `execute_cancellable` añade ejecución por pasos con cancelación y eventos.

## Uso

```rust
let cancel = Arc::new(AtomicBool::new(false));
let results = execute_cancellable(&graph, Target::Desktop, cancel, |event| {
    // Enviar a una cola acotada; no bloquear el worker.
})?;
```

- `StepStarted`: inicio de paso.
- `StepOutput`: stdout/stderr acumulados al terminar el proceso.
- `StepFinished`: paso validado y completado.
- `BuildCancelled`: notificación previa a devolver `BuildError::Cancelled`.
- `BuildFinished`: todos los pasos terminaron correctamente.

La función es bloqueante para quien la invoca: debe ejecutarse dentro de un worker. La cancelación detiene el proceso hijo directo; no garantiza terminar todos sus descendientes en todas las plataformas. No usar desde ImGui.
