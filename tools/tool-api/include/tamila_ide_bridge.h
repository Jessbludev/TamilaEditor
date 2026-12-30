/* Tamila Micro IDE bridge — ABI v1 contract draft.
 * Runtime exports are not wired yet. All buffers are caller-owned.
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
/* Planned exports, implemented only after ABI review:
 * tamila_ide_create(config, out_handle)
 * tamila_ide_lsp_start(handle)
 * tamila_ide_document_open/change/close(handle, ...)
 * tamila_ide_poll_event(handle, out_event, payload, capacity, out_required)
 * tamila_ide_build_start(handle, request_json, len, out_build_id)
 * tamila_ide_build_cancel(handle, build_id)
 * tamila_ide_destroy(handle)
 */
#ifdef __cplusplus
}
#endif
#endif
