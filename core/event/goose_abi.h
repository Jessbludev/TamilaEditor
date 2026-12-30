// goose_abi.h — frontera C entre el core Zig y los módulos Goose.
//
// Regla que este header existe para hacer cumplir: **el payload que cruza la
// frontera es plano**. Goose rechaza en la declaración cualquier firma con tipos
// que no tengan representación C, y sus hilos solo pasan valores planos; un
// puntero o una referencia en medio rompería ambas reglas y, peor, introduciría
// exactamente el "ajuste de punteros a mano" que ADR-0002 quiere evitar.
//
// Por eso los sizeof de abajo están fijados con _Static_assert: si alguien
// añade un puntero, el C no compila.
//
// BIG O por operación:
//   tamila_goose_event_poll : O(1) — lee el siguiente evento del bus.
//   tamila_goose_event_emit : O(1) — encola un evento hacia el engine.
//   tamila_goose_state      : O(1) — copia del estado plano del módulo.
#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Tipos de evento que el engine puede entregar a un módulo.
enum {
    TAMILA_GOOSE_EVENT_NONE = 0,
    TAMILA_GOOSE_EVENT_SCENE_OBJECT_CREATED = 1,
    TAMILA_GOOSE_EVENT_SCENE_OBJECT_DESTROYED = 2,
    TAMILA_GOOSE_EVENT_TRANSFORM_CHANGED = 3,
    TAMILA_GOOSE_EVENT_TIMELINE_PLAYHEAD = 4,
    TAMILA_GOOSE_EVENT_TIMELINE_CLIP = 5,
    TAMILA_GOOSE_EVENT_ASSET_IMPORTED = 6,
    TAMILA_GOOSE_EVENT_DIAGNOSTIC = 7,
    TAMILA_GOOSE_EVENT_MODULE_COMMAND = 8,
    TAMILA_GOOSE_EVENT_MODULE_EVENT = 9
};

/// Referencia a una entidad: índice + generación. Nunca un puntero.
typedef struct {
    uint32_t index;
    uint32_t generation;
} TamilaGooseHandle;

/// Evento plano que cruza la frontera. Tamaño fijo, sin punteros.
typedef struct {
    uint32_t kind;      /// TAMILA_GOOSE_EVENT_*
    uint32_t module;    /// módulo destinatario o emisor (0 = ninguno)
    TamilaGooseHandle target;
    uint64_t a;         /// carga útil opaca pero plana
    uint64_t b;
    uint64_t seq;       /// secuencia global: un hueco delata una pérdida
} TamilaGooseEvent;

/// Estado que un módulo expone a su ventana. Plano, para poder dibujarlo.
typedef struct {
    uint32_t kind;      /// tipo de estado (0 = ninguno)
    uint32_t count;     /// elementos válidos
    uint64_t a;
    uint64_t b;
    float f;
} TamilaGooseState;

_Static_assert(sizeof(TamilaGooseHandle) == 8, "el handle debe ser plano y de 8 bytes");
_Static_assert(sizeof(TamilaGooseEvent) == 40, "el evento debe ser plano y de 40 bytes");
_Static_assert(sizeof(TamilaGooseState) == 32, "el estado debe ser plano y de 32 bytes");

/// Devuelve el siguiente evento pendiente para el módulo dado.
/// Devuelve 0 si no hay ninguno. O(1).
int tamila_goose_event_poll(uint32_t module, TamilaGooseEvent *out);

/// Encola un evento del módulo hacia el engine. O(1). Devuelve 0 si el bus está lleno.
int tamila_goose_event_emit(uint32_t module, uint32_t kind, uint64_t a, uint64_t b);

/// Copia del estado plano del módulo. O(1). Devuelve 0 si no hay estado.
int tamila_goose_state(uint32_t module, TamilaGooseState *out);

#ifdef __cplusplus
}
#endif