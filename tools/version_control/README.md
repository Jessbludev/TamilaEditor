# version_control

VCS local para **assets, objetos y estados**. El código sigue en Git: cada commit puede guardar el hash del commit
de Git (`code_ref`, autodetectado leyendo `.git` sin invocar `git`), de modo que proyecto y código quedan emparejados.

```
Chunk (CDC 16/64/256 KiB, id = BLAKE3) → Blob → Manifest (path → blob,size,mode) → Commit (+padres,autor,ts,code_ref) → Ref
```

| Crate | Rol |
|---|---|
| `core` | Modelo + ports (`ObjectStore`, `RefStore`, `StateStore`) + operaciones puras (ingest, diff, history, merge_base, reachable, fsck). Adapters en memoria para tests |
| `store` | Adapters en disco: `DiskStore` (raw / LZ4 / Zstd, hot cache, densify, GC con gracia), `FileRefs` (CAS atómico) |
| `repo` | `Repo` (working tree, commits, ramas/tags, autosave, checkout seguro, GC, fsck), `RepoFs` (commit como `FileSystem`), `VersionControlTool` |

## Qué hace

- **Dedupe a nivel de chunk**: editar 64 bytes de un asset de 2 MB añade ~decenas de KB, no 2 MB.
- **Tiers**: ingest barato con LZ4 (o raw si es incompresible: magic bytes + muestreo); `densify` recomprime a Zstd en segundo plano con presupuesto de bytes y tiempo.
- **Autosave** en `refs/autosave/<rama>` sin tocar la rama ni HEAD; un commit explícito lo reemplaza.
- **Historia virtual**: `repo.repo_fs("v1")` se monta en el VFS (`/history/v1/...`); el working tree sigue siendo real para Blender y compañía.
- **Estado rápido**: caché de stat con regla racy-clean; no re-hashea lo que no cambió.
- **API**: Rust (`Repo`), tool (`status/commit/autosave/log/checkout/branches/create_branch/diff`) y C ABI (`tamila_vcs_*`, polling de eventos).

## Seguridad e integridad

- Cada lectura verifica el BLAKE3; `fsck` recorre el grafo desde todas las refs y además verifica físicamente cada objeto.
- Escritura: datos → `fsync` → `rename` → `fsync(dir)`. Lock entre procesos con detección de lock huérfano.
- `checkout` rechaza rutas con `..`, symlinks en el camino y sobrescribir cambios sin confirmar; **nunca borra archivos no versionados**.
- El GC respeta un periodo de gracia, refresca el mtime de objetos reutilizados y trata como vivo el contenido ya ingerido por la caché de stat.
- Todo objeto decodificado tiene límites (entradas, rutas, tamaño); los symlinks no se versionan.

## Límites actuales (por diseño)

Un solo usuario, local. Directorios vacíos no se versionan. Materialización eager (sin working dir virtualizado).
Sin merge ni locks por path: llegan con la sincronización entre equipos, como adapters remotos tras los mismos ports.

## Diferido (aprobado como fase posterior)

Packs append-only con índice persistente (redb) y Bloom; política de tiers con histéresis; diccionarios Zstd por clase;
`StateStore` en disco (snapshot + op-log) cuando exista el engine; miniaturas/derivados con clave `(hash_origen, params)`;
sincronización y locks con lease; bus de mensajes del editor.
