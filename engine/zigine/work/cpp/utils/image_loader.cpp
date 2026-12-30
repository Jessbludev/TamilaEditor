// cpp/utils/image_loader.cpp - stb_image wrapper
//
// Loads PNG/JPG/BMP/etc via stb_image (vendored under cpp/third_party/stb_image.h).
// Returns pixel data to Zig via the C ABI declared in image_loader.h.
//
// On systems without stb_image vendored, returns nullptr (Zig falls back
// to a solid-color image).

#include "image_loader.h"

#if __has_include("../third_party/stb_image.h")
#define STB_IMAGE_IMPLEMENTATION
#define STBI_NO_PSD
#define STBI_NO_TGA
#define STBI_NO_GIF
#define STBI_NO_HDR
#define STBI_NO_PIC
#define STBI_NO_PNM
#include "../third_party/stb_image.h"
#define ZIGINE_HAVE_STB 1
#endif

#include <cstdio>
#include <cstring>
#include <cstdlib>

extern "C" {

unsigned char* zigine_image_load(const char* path, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels) {
#ifdef ZIGINE_HAVE_STB
    int w = 0, h = 0, c = 0;
    unsigned char* data = stbi_load(path, &w, &h, &c, 0);
    if (!data) {
        std::fprintf(stderr, "stbi_load failed: %s (%s)\n", path, stbi_failure_reason());
        return nullptr;
    }
    *out_w = (uint32_t)w;
    *out_h = (uint32_t)h;
    *out_channels = (uint32_t)c;
    return data;
#else
    (void)path;
    *out_w = 0;
    *out_h = 0;
    *out_channels = 0;
    return nullptr;
#endif
}

unsigned char* zigine_image_load_mem(const unsigned char* data, uint64_t len, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels) {
#ifdef ZIGINE_HAVE_STB
    int w = 0, h = 0, c = 0;
    unsigned char* pixels = stbi_load_from_memory(data, (int)len, &w, &h, &c, 0);
    if (!pixels) return nullptr;
    *out_w = (uint32_t)w;
    *out_h = (uint32_t)h;
    *out_channels = (uint32_t)c;
    return pixels;
#else
    (void)data; (void)len;
    *out_w = 0; *out_h = 0; *out_channels = 0;
    return nullptr;
#endif
}

void zigine_image_free(unsigned char* ptr, uint64_t len) {
    (void)len;
#ifdef ZIGINE_HAVE_STB
    if (ptr) stbi_image_free(ptr);
#else
    if (ptr) std::free(ptr);
#endif
}

bool zigine_image_info(const char* path, uint32_t* out_w, uint32_t* out_h, uint32_t* out_channels) {
#ifdef ZIGINE_HAVE_STB
    int w, h, c;
    if (stbi_info(path, &w, &h, &c)) {
        *out_w = (uint32_t)w;
        *out_h = (uint32_t)h;
        *out_channels = (uint32_t)c;
        return true;
    }
#endif
    (void)path;
    *out_w = 0; *out_h = 0; *out_channels = 0;
    return false;
}

} // extern "C"
