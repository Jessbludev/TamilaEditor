// cpp/utils/image_loader.h - Image loader C ABI (wraps stb_image)
#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

// Returns pointer to pixel data (caller must zigine_image_free).
// On failure, returns nullptr.
// *out_channels: 1 (grey), 2 (grey+alpha), 3 (rgb), 4 (rgba)
unsigned char* zigine_image_load(const char* path, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels);
unsigned char* zigine_image_load_mem(const unsigned char* data, uint64_t len, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels);
void zigine_image_free(unsigned char* ptr, uint64_t len);

// Quick info check (no pixel load).
bool zigine_image_info(const char* path, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels);

#ifdef __cplusplus
}
#endif
