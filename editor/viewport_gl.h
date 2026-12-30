// Render del viewport (OpenGL 3.3 en un FBO). C ABI para Zig.
#pragma once
#include <stdbool.h>
#ifdef __cplusplus
extern "C" {
#endif
/// Decodifica PNG/JPEG a RGBA8. NULL si falla. Seguro fuera del hilo de UI.
unsigned char *tamila_img_decode(const unsigned char *data, int len, int *w, int *h);
void tamila_img_free(unsigned char *p);

unsigned tamila_vp_texture(const unsigned char *rgba, int w, int h);
/// Malla dinámica: vértices = pos3 normal3 uv2. Devuelve su índice (máx. 256).
int  tamila_vp_mesh(int vertex_count, const unsigned *indices, int index_count, unsigned texture, const float *base_color);
void tamila_vp_update(int mesh, const float *vertices);
/// Dibuja la escena y la pone como imagen en la ventana ImGui actual.
void tamila_vp_draw(const float *center, float radius, float *yaw, float *pitch, float *zoom);
#ifdef __cplusplus
}
#endif
