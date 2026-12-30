/* Generado por build.rs con cbindgen. NO EDITAR. */

#ifndef TAMILA_H
#define TAMILA_H

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

#define TAMILA_OK 0

#define TAMILA_ERR_NULL_ARG 1

#define TAMILA_ERR_INVALID_UTF8 2

#define TAMILA_ERR_NOT_FOUND 3

#define TAMILA_ERR_IO 4

#define TAMILA_ERR_FORMAT 5

#define TAMILA_ERR_INTEGRITY 6

#define TAMILA_ERR_INVALID 7

#define TAMILA_ERR_SIGNATURE 8

#define TAMILA_ERR_OUT_OF_RANGE 9

#define TAMILA_ERR_NOTHING_TO_COMMIT 10

#define TAMILA_ERR_DIRTY 11

#define TAMILA_ERR_LOCKED 12

#define TAMILA_ERR_UNKNOWN_REV 13

#define TAMILA_ERR_EXISTS 14

#define TAMILA_ERR_PANIC 99

#define TAMILA_HASH_LEN 32

#define TAMILA_PUBKEY_LEN 32

#define TAMILA_SIG_LEN 64

#define TAMILA_VCS_EVENT_COMMIT_CREATED 1

#define TAMILA_VCS_EVENT_AUTOSAVE_CREATED 2

#define TAMILA_VCS_EVENT_REF_MOVED 3

#define TAMILA_VCS_EVENT_CHECKED_OUT 4

#define TAMILA_VCS_EVENT_GC_FINISHED 5

/**
 * Instantánea de cambios (opaca).
 */
typedef struct TamilaChangeList TamilaChangeList;

/**
 * Hasher BLAKE3 incremental (opaco).
 */
typedef struct TamilaHasher TamilaHasher;

/**
 * Instantánea de historial (opaca).
 */
typedef struct TamilaLogList TamilaLogList;

/**
 * Pack `.tpk` abierto (opaco).
 */
typedef struct TamilaPack TamilaPack;

/**
 * Repositorio abierto (opaco).
 */
typedef struct TamilaRepo TamilaRepo;

/**
 * Información de una entrada del índice. `path_ptr` NO está terminado en NUL y vive mientras el pack esté abierto.
 */
typedef struct TamilaEntryInfo {
  const uint8_t *path_ptr;
  size_t path_len;
  uint64_t size;
  /**
   * 1 si es directorio.
   */
  uint8_t is_dir;
} TamilaEntryInfo;

/**
 * Búfer devuelto al llamador; liberar con `tamila_buffer_free`.
 */
typedef struct TamilaBuffer {
  uint8_t *ptr;
  size_t len;
} TamilaBuffer;

/**
 * Cambio del árbol de trabajo. `kind`: 0 = añadido, 1 = modificado, 2 = borrado. `path_ptr` sin NUL.
 */
typedef struct TamilaChangeInfo {
  uint8_t kind;
  const uint8_t *path_ptr;
  size_t path_len;
} TamilaChangeInfo;

typedef struct TamilaLogEntry {
  uint8_t id[32];
  uint64_t timestamp;
  const uint8_t *message_ptr;
  size_t message_len;
  const uint8_t *author_ptr;
  size_t author_len;
  size_t parent_count;
} TamilaLogEntry;

typedef struct TamilaVcsEvent {
  uint8_t kind;
  /**
   * Commit implicado (ceros si no aplica).
   */
  uint8_t id[32];
  /**
   * GC: objetos eliminados.
   */
  uint64_t value;
} TamilaVcsEvent;

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/**
 * Versión de la biblioteca (cadena estática terminada en NUL; no liberar).
 */
const char *tamila_version(void);

/**
 * Copia el mensaje del último error de este hilo en `buf` (terminado en NUL, truncado a `cap`).
 * Devuelve la longitud completa del mensaje (sin NUL); con `buf == NULL` solo devuelve la longitud.
 *
 * # Safety
 * `buf` debe ser nulo o apuntar a `cap` bytes escribibles.
 */
size_t tamila_last_error(char *buf, size_t cap);

/**
 * BLAKE3 de `data[0..len]` en `out[0..32]`.
 *
 * # Safety
 * `data` válido para `len` bytes (o nulo si `len == 0`); `out` válido para 32 bytes.
 */
int32_t tamila_b3_hash(const uint8_t *data, size_t len, uint8_t *out);

struct TamilaHasher *tamila_b3_hasher_new(void);

/**
 * # Safety
 * `h` debe ser un puntero devuelto por `tamila_b3_hasher_new` aún no liberado.
 */
int32_t tamila_b3_hasher_update(struct TamilaHasher *h, const uint8_t *data, size_t len);

/**
 * Escribe el hash en `out[0..32]` sin consumir el hasher (se puede seguir actualizando).
 *
 * # Safety
 * `h` válido; `out` válido para 32 bytes.
 */
int32_t tamila_b3_hasher_finalize(const struct TamilaHasher *h, uint8_t *out);

/**
 * # Safety
 * `h` nulo o devuelto por `tamila_b3_hasher_new`; no usar tras liberar.
 */
void tamila_b3_hasher_free(struct TamilaHasher *h);

/**
 * Verifica una firma ed25519 con separación de dominio (`context`, UTF-8 terminado en NUL).
 * Devuelve `TAMILA_OK` si es válida y `TAMILA_ERR_SIGNATURE` si no.
 *
 * # Safety
 * `pubkey` 32 bytes, `sig` 64 bytes, `context` cadena C, `msg` válido para `msg_len` bytes.
 */
int32_t tamila_sign_verify(const uint8_t *pubkey,
                           const char *context,
                           const uint8_t *msg,
                           size_t msg_len,
                           const uint8_t *sig);

/**
 * Abre un pack, validando header, footer, hash del índice y estructura del índice.
 *
 * # Safety
 * `path` cadena C UTF-8; `out` apunta a un `TamilaPack*` escribible. En error `*out` queda en NULL.
 */
int32_t tamila_pack_open(const char *path, struct TamilaPack **out);

/**
 * # Safety
 * `p` nulo o devuelto por `tamila_pack_open`.
 */
void tamila_pack_free(struct TamilaPack *p);

/**
 * Número de entradas (archivos + directorios); 0 si `p` es nulo.
 *
 * # Safety
 * `p` nulo o válido.
 */
size_t tamila_pack_entry_count(const struct TamilaPack *p);

/**
 * Entrada `idx` (0-based, ordenadas por ruta).
 *
 * # Safety
 * `p` válido; `out` escribible.
 */
int32_t tamila_pack_entry_info(const struct TamilaPack *p, size_t idx, struct TamilaEntryInfo *out);

/**
 * Lee un archivo completo (verificando hashes de chunks y de contenido).
 *
 * # Safety
 * `p` válido, `path` cadena C, `out` escribible. En éxito, liberar `*out` con `tamila_buffer_free`.
 */
int32_t tamila_pack_read(const struct TamilaPack *p,
                         const char *path,
                         struct TamilaBuffer *out);

/**
 * # Safety
 * `buf` debe provenir de `tamila_pack_read` y no haberse liberado antes.
 */
void tamila_buffer_free(struct TamilaBuffer buf);

/**
 * Verifica todo el pack. `TAMILA_OK` si es íntegro; si no, `TAMILA_ERR_INTEGRITY` con el primer problema en `tamila_last_error`.
 *
 * # Safety
 * `p` válido.
 */
int32_t tamila_pack_verify(const struct TamilaPack *p);

/**
 * Extrae todo el pack bajo `dest` (rechaza rutas inseguras y symlinks). `overwrite != 0` reemplaza archivos existentes.
 *
 * # Safety
 * `p` válido; `dest` cadena C.
 */
int32_t tamila_pack_extract(const struct TamilaPack *p,
                            const char *dest,
                            uint8_t overwrite);

/**
 * Valida un `manifest.toml` (esquema + reglas de seguridad). El motivo del rechazo queda en `tamila_last_error`.
 *
 * # Safety
 * `toml` válido para `len` bytes.
 */
int32_t tamila_manifest_validate(const uint8_t *toml,
                                 size_t len);

/**
 * Crea un repositorio en `path` (el directorio debe existir).
 *
 * # Safety
 * `path` cadena C UTF-8; `out` escribible. En error `*out` queda NULL.
 */
int32_t tamila_vcs_init(const char *path, struct TamilaRepo **out);

/**
 * Abre un repositorio existente.
 *
 * # Safety
 * Igual que `tamila_vcs_init`.
 */
int32_t tamila_vcs_open(const char *path, struct TamilaRepo **out);

/**
 * # Safety
 * `r` nulo o devuelto por `tamila_vcs_init/open`.
 */
void tamila_vcs_free(struct TamilaRepo *r);

/**
 * # Safety
 * `r` válido; `author` cadena C.
 */
int32_t tamila_vcs_set_author(const struct TamilaRepo *r, const char *author);

/**
 * Confirma el estado actual. `out_id` recibe los 32 bytes del commit. `TAMILA_ERR_NOTHING_TO_COMMIT` si no hay cambios.
 *
 * # Safety
 * `r` válido; `message` cadena C; `out_id` válido para 32 bytes (puede ser NULL si no interesa).
 */
int32_t tamila_vcs_commit(const struct TamilaRepo *r,
                          const char *message,
                          uint8_t *out_id);

/**
 * Autosave en el shadow-ref. `*created` = 1 si se creó un commit de autosave (y `out_id` lo recibe), 0 si no había cambios.
 *
 * # Safety
 * `r` válido; `out_id` 32 bytes o NULL; `created` escribible o NULL.
 */
int32_t tamila_vcs_autosave(const struct TamilaRepo *r,
                            uint8_t *out_id,
                            uint8_t *created);

/**
 * Commit de HEAD. `*has_commit` = 0 en una rama sin commits.
 *
 * # Safety
 * `r` válido; `out_id` 32 bytes; `has_commit` escribible.
 */
int32_t tamila_vcs_head(const struct TamilaRepo *r, uint8_t *out_id, uint8_t *has_commit);

/**
 * Materializa `rev` (HEAD, rama, tag o hash). `written`/`removed` pueden ser NULL.
 *
 * # Safety
 * `r` válido; `rev` cadena C; contadores escribibles o NULL.
 */
int32_t tamila_vcs_checkout(const struct TamilaRepo *r,
                            const char *rev,
                            uint8_t force,
                            uint64_t *written,
                            uint64_t *removed);

/**
 * # Safety
 * `r` válido; `name` cadena C; `at` cadena C o NULL (= HEAD).
 */
int32_t tamila_vcs_create_branch(const struct TamilaRepo *r, const char *name, const char *at);

/**
 * # Safety
 * `r` válido; `name` cadena C.
 */
int32_t tamila_vcs_delete_branch(const struct TamilaRepo *r, const char *name);

/**
 * # Safety
 * `r` válido; `name` cadena C; `at` cadena C o NULL.
 */
int32_t tamila_vcs_tag(const struct TamilaRepo *r, const char *name, const char *at);

/**
 * Lee un archivo en una revisión. Liberar con `tamila_buffer_free`.
 *
 * # Safety
 * `r` válido; `rev` y `path` cadenas C; `out` escribible.
 */
int32_t tamila_vcs_read_file(const struct TamilaRepo *r,
                             const char *rev,
                             const char *path,
                             struct TamilaBuffer *out);

/**
 * Calcula el estado (cambios respecto a HEAD) como una lista inmutable.
 *
 * # Safety
 * `r` válido; `out` escribible. Liberar con `tamila_vcs_change_list_free`.
 */
int32_t tamila_vcs_status(const struct TamilaRepo *r, struct TamilaChangeList **out);

/**
 * # Safety
 * `l` nulo o válido.
 */
size_t tamila_vcs_change_list_len(const struct TamilaChangeList *l);

/**
 * # Safety
 * `l` válido; `out` escribible.
 */
int32_t tamila_vcs_change_list_get(const struct TamilaChangeList *l,
                                   size_t idx,
                                   struct TamilaChangeInfo *out);

/**
 * # Safety
 * `l` nulo o devuelto por `tamila_vcs_status`.
 */
void tamila_vcs_change_list_free(struct TamilaChangeList *l);

/**
 * Historial desde HEAD (hasta `limit` commits).
 *
 * # Safety
 * `r` válido; `out` escribible. Liberar con `tamila_vcs_log_free`.
 */
int32_t tamila_vcs_log(const struct TamilaRepo *r, size_t limit, struct TamilaLogList **out);

/**
 * # Safety
 * `l` nulo o válido.
 */
size_t tamila_vcs_log_len(const struct TamilaLogList *l);

/**
 * # Safety
 * `l` válido; `out` escribible.
 */
int32_t tamila_vcs_log_get(const struct TamilaLogList *l, size_t idx, struct TamilaLogEntry *out);

/**
 * # Safety
 * `l` nulo o devuelto por `tamila_vcs_log`.
 */
void tamila_vcs_log_free(struct TamilaLogList *l);

/**
 * Extrae el siguiente evento pendiente. Devuelve 1 si escribió uno en `out`, 0 si no hay más (o error).
 * Pensado para llamarse en el bucle del editor; no bloquea.
 *
 * # Safety
 * `r` válido; `out` escribible.
 */
int32_t tamila_vcs_poll_event(const struct TamilaRepo *r,
                              struct TamilaVcsEvent *out);

/**
 * GC de objetos inalcanzables con periodo de gracia. `removed`/`freed_bytes` pueden ser NULL.
 *
 * # Safety
 * `r` válido; contadores escribibles o NULL.
 */
int32_t tamila_vcs_gc(const struct TamilaRepo *r,
                      uint64_t grace_secs,
                      uint64_t *removed,
                      uint64_t *freed_bytes);

/**
 * Verificación de integridad. `TAMILA_OK` si todo está íntegro; si no, `TAMILA_ERR_INTEGRITY`.
 *
 * # Safety
 * `r` válido.
 */
int32_t tamila_vcs_fsck(const struct TamilaRepo *r);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* TAMILA_H */
