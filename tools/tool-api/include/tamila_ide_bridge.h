/* Tamila Micro IDE bridge — ABI v1 contract draft.
 * Implementado por tools/ide-bridge. All buffers are caller-owned.
 */
#ifndef TAMILA_IDE_BRIDGE_H
#define TAMILA_IDE_BRIDGE_H
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
#define TAMILA_IDE_ABI_VERSION 1u
typedef struct tamila_ide_handle tamila_ide_handle;
typedef enum tamila_ide_status {
  TAMILA_IDE_OK = 0, TAMILA_IDE_INVALID_ARGUMENT = 1,
  TAMILA_IDE_NOT_READY = 2, TAMILA_IDE_QUEUE_FULL = 3,
  TAMILA_IDE_BUFFER_TOO_SMALL = 4, TAMILA_IDE_INTERNAL = 5
} tamila_ide_status;
typedef enum tamila_ide_event_kind {
  TAMILA_IDE_EVENT_NONE = 0, TAMILA_IDE_EVENT_LSP_STATE = 1,
  TAMILA_IDE_EVENT_DIAGNOSTICS = 2, TAMILA_IDE_EVENT_BUILD_STATE = 3,
  TAMILA_IDE_EVENT_BUILD_OUTPUT = 4, TAMILA_IDE_EVENT_ERROR = 5
} tamila_ide_event_kind;
typedef struct tamila_ide_config_v1 {
  uint32_t struct_size;
  uint32_t abi_version;
  const char *workspace_root_utf8;
  const char *goose_executable_utf8;
  uint32_t command_queue_capacity;
  uint32_t event_queue_capacity;
  uint32_t shutdown_timeout_ms;
} tamila_ide_config_v1;
typedef struct tamila_ide_event_v1 {
  uint32_t struct_size;
  uint32_t abi_version;
  uint32_t kind;
  uint32_t code;
  uint64_t object_id;
  uint64_t document_version;
  uint32_t payload_length;
} tamila_ide_event_v1;
/* Un handle se usa desde un solo hilo. poll_event no bloquea:
 * devuelve NOT_READY sin eventos y BUFFER_TOO_SMALL sin descartar el evento.
 * destroy puede tardar hasta shutdown_timeout_ms * 2.
 * Diagnósticos: líneas "línea\tcolumna\tseveridad\tmensaje", base 0.
 * BUILD_STATE: code 1 en curso, 2 correcto, 3 falló, 4 cancelado. */
int tamila_ide_create(const tamila_ide_config_v1 *config, tamila_ide_handle **out);
int tamila_ide_lsp_start(tamila_ide_handle *h);
int tamila_ide_document_open(tamila_ide_handle *h, const char *abs_path, const uint8_t *text, size_t len, int64_t version);
int tamila_ide_document_change(tamila_ide_handle *h, const char *abs_path, const uint8_t *text, size_t len, int64_t version);
int tamila_ide_document_close(tamila_ide_handle *h, const char *abs_path);
int tamila_ide_poll_event(tamila_ide_handle *h, tamila_ide_event_v1 *ev, uint8_t *payload, size_t capacity, size_t *required);
int tamila_ide_build_start(tamila_ide_handle *h, const char *abs_path);
int tamila_ide_build_cancel(tamila_ide_handle *h);
void tamila_ide_destroy(tamila_ide_handle *h);
#ifdef __cplusplus
}
#endif
#endif
