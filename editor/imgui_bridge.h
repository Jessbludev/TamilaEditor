// imgui_bridge.h — puente C ABI entre Zig (lógica + UI) y el runtime ImGui/GLFW (C++).
//
// El core del editor vive en Zig; ImGui y GLFW son C++ y no se enlazan directamente
// con Zig. Este header es la frontera: superficie C estable, sin tipos de C++.
//
// Los flags de ventana replican los valores de ImGuiWindowFlags para que Zig
// pueda pedir docks, sin títulos o sin scroll sin incluir la cabecera C++.
#pragma once

// translate-c compila este header en modo C: necesita stdbool.h (en C++ el bool
// es builtin, pero el traductor de Zig no lo asume).
#include <stdbool.h>
#include "viewport_gl.h"
#include "tamila_ide_bridge.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct TamilaUi TamilaUi;

// Flags (mismos valores que ImGuiWindowFlags)
enum {
    TAMILA_UI_FLAG_NONE = 0,
    TAMILA_UI_FLAG_NO_TITLE_BAR = 1 << 0,
    TAMILA_UI_FLAG_NO_RESIZE = 1 << 1,
    TAMILA_UI_FLAG_NO_MOVE = 1 << 2,
    TAMILA_UI_FLAG_NO_SCROLLBAR = 1 << 3,
    TAMILA_UI_FLAG_NO_COLLAPSE = 1 << 4,
    TAMILA_UI_FLAG_ALWAYS_AUTO_RESIZE = 1 << 5,
    TAMILA_UI_FLAG_NO_BACKGROUND = 1 << 6,
    TAMILA_UI_FLAG_MENU_BAR = 1 << 7,
    TAMILA_UI_FLAG_NO_NAV = 1 << 17,
    TAMILA_UI_FLAG_NO_DECORATION = 43,
};

TamilaUi *tamila_ui_create(const char *title, int width, int height);
void      tamila_ui_destroy(TamilaUi *ui);

bool      tamila_ui_frame_begin(TamilaUi *ui);
void      tamila_ui_frame_end(TamilaUi *ui);
bool      tamila_ui_should_close(TamilaUi *ui);
void      tamila_ui_pump_events(TamilaUi *ui);

// Una sola vez al arrancar: reparte los docks según el diseño de la interfaz.
void      tamila_ui_build_dock_layout(TamilaUi *ui);

bool      tamila_ui_begin(TamilaUi *ui, const char *name, int flags);
void      tamila_ui_end(TamilaUi *ui);
void      tamila_ui_text(TamilaUi *ui, const char *s);
void      tamila_ui_textf(TamilaUi *ui, const char *fmt, ...);
/// Texto con un entero detrás. Las funciones C variádicas no admiten tuplas de
/// Zig, así que el valor viaja tipado.
void      tamila_ui_text_int(TamilaUi *ui, const char *label, int value);
bool      tamila_ui_button(TamilaUi *ui, const char *label);
bool      tamila_ui_checkbox(TamilaUi *ui, const char *label, int *value);
bool      tamila_ui_selectable(TamilaUi *ui, const char *label, bool selected);
bool      tamila_ui_slider_float(TamilaUi *ui, const char *label, float *value, float min_value, float max_value);
bool      tamila_ui_input_text(TamilaUi *ui, const char *label, char *buffer, int buffer_size);
void      tamila_ui_separator(TamilaUi *ui);
void      tamila_ui_same_line(TamilaUi *ui);
void      tamila_ui_set_next_window_size(TamilaUi *ui, float w, float h);
void      tamila_ui_set_next_window_pos(TamilaUi *ui, float x, float y);
int       tamila_ui_get_frame_count(TamilaUi *ui);
void      tamila_ui_rail(TamilaUi *ui);
/// Editor de código con números de línea; `marks` son líneas (base 0) con problema.
bool      tamila_ui_code(char *buffer, int size, const int *marks, int mark_count);
void      tamila_ui_focus(const char *window);
void      tamila_ui_cancel_close(TamilaUi *ui);
/// Diálogo modal: 0 abierto, 1 guardar, 2 descartar, 3 cancelar.
int       tamila_ui_unsaved_dialog(void);
void      tamila_ui_capture(TamilaUi *ui, const char *path);

#ifdef __cplusplus
}
#endif
