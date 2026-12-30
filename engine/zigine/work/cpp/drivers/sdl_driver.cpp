// cpp/drivers/sdl_driver.cpp - SDL3 platform driver implementation
//
// Owns all SDL3 state. Zig code only sees the C ABI in sdl_driver.h.
// Falls back to a stub when SDL3 is not available, so the engine still
// compiles and runs in headless mode (no window).
//
// COMPILATION:
//   When SDL3 is installed (system or vendored under cpp/third_party/SDL3/include),
//   define ZIGINE_USE_SDL3 to enable actual window creation.

#include "sdl_driver.h"

#if __has_include(<SDL3/SDL.h>)
#define ZIGINE_USE_SDL3 1
#include <SDL3/SDL.h>
#include <SDL3/SDL_vulkan.h>
#endif

#include <cstring>
#include <vector>

namespace {

struct ZigineWindowImpl {
#ifdef ZIGINE_USE_SDL3
    SDL_Window* sdl_window = nullptr;
    bool should_close = false;
#else
    bool should_close = false;
    uint32_t width = 1280;
    uint32_t height = 720;
#endif
};

bool g_sdl_initialized = false;

} // namespace

extern "C" {

bool zigine_sdl_init(void) {
#ifdef ZIGINE_USE_SDL3
    if (g_sdl_initialized) return true;
    if (!SDL_Init(SDL_INIT_VIDEO | SDL_INIT_EVENTS)) {
        return false;
    }
    g_sdl_initialized = true;
    return true;
#else
    g_sdl_initialized = true;
    return true;
#endif
}

void zigine_sdl_quit(void) {
#ifdef ZIGINE_USE_SDL3
    if (g_sdl_initialized) {
        SDL_Quit();
        g_sdl_initialized = false;
    }
#else
    g_sdl_initialized = false;
#endif
}

ZigineWindowHandle* zigine_sdl_create_window(const char* title, uint32_t w, uint32_t h, uint32_t flags) {
    if (!g_sdl_initialized) {
        if (!zigine_sdl_init()) return nullptr;
    }
    auto* impl = new ZigineWindowImpl();
#ifdef ZIGINE_USE_SDL3
    SDL_WindowFlags sdl_flags = 0;
    if (flags & 0x20) sdl_flags |= SDL_WINDOW_RESIZABLE;
    if (flags & 0x1)  sdl_flags |= SDL_WINDOW_FULLSCREEN;
    sdl_flags |= SDL_WINDOW_VULKAN;
    impl->sdl_window = SDL_CreateWindow(title, (int)w, (int)h, sdl_flags);
    if (!impl->sdl_window) {
        delete impl;
        return nullptr;
    }
#else
    impl->width = w;
    impl->height = h;
    (void)title; (void)flags;
#endif
    return (ZigineWindowHandle*)impl;
}

void zigine_sdl_destroy_window(ZigineWindowHandle* w) {
    auto* impl = (ZigineWindowImpl*)w;
    if (!impl) return;
#ifdef ZIGINE_USE_SDL3
    if (impl->sdl_window) SDL_DestroyWindow(impl->sdl_window);
#endif
    delete impl;
}

uint32_t zigine_sdl_poll_events(ZigineWindowHandle* w, ZigineEventBuf* out_buf) {
    auto* impl = (ZigineWindowImpl*)w;
    if (!impl) return 0;
    out_buf->count = 0;
#ifdef ZIGINE_USE_SDL3
    SDL_Event ev;
    while (SDL_PollEvent(&ev) && out_buf->count < 64) {
        auto& e = out_buf->events[out_buf->count];
        std::memset(&e, 0, sizeof(e));
        switch (ev.type) {
            case SDL_EVENT_QUIT:
                e.type = 1; // quit
                impl->should_close = true;
                break;
            case SDL_EVENT_WINDOW_RESIZED:
                e.type = 2; // resized
                e.a = ev.window.data1;
                e.b = ev.window.data2;
                break;
            case SDL_EVENT_KEY_DOWN:
                e.type = 3; // key_down
                e.a = ev.key.keysym.scancode;
                break;
            case SDL_EVENT_KEY_UP:
                e.type = 4; // key_up
                e.a = ev.key.keysym.scancode;
                break;
            case SDL_EVENT_MOUSE_MOTION:
                e.type = 5; // mouse_move
                e.a = (uint32_t)ev.motion.x;
                e.b = (uint32_t)ev.motion.y;
                break;
            case SDL_EVENT_MOUSE_BUTTON_DOWN:
                e.type = 6; // mouse_down
                e.a = ev.button.button;
                break;
            case SDL_EVENT_MOUSE_BUTTON_UP:
                e.type = 7; // mouse_up
                e.a = ev.button.button;
                break;
            case SDL_EVENT_MOUSE_WHEEL:
                e.type = 8; // mouse_wheel
                e.a = (uint32_t)(ev.wheel.y * 100);
                break;
            default:
                continue;
        }
        out_buf->count++;
    }
#endif
    return out_buf->count;
}

void zigine_sdl_window_size(ZigineWindowHandle* w, uint32_t* out_w, uint32_t* out_h) {
    auto* impl = (ZigineWindowImpl*)w;
    if (!impl) {
        *out_w = 0;
        *out_h = 0;
        return;
    }
#ifdef ZIGINE_USE_SDL3
    if (impl->sdl_window) {
        int w = 0, h = 0;
        SDL_GetWindowSize(impl->sdl_window, &w, &h);
        *out_w = (uint32_t)w;
        *out_h = (uint32_t)h;
        return;
    }
#endif
    *out_w = impl ? impl->width : 0;
    *out_h = impl ? impl->height : 0;
}

bool zigine_sdl_window_should_close(ZigineWindowHandle* w) {
    auto* impl = (ZigineWindowImpl*)w;
    return impl ? impl->should_close : true;
}

uint64_t zigine_sdl_get_win_handle(ZigineWindowHandle* w) {
    auto* impl = (ZigineWindowImpl*)w;
    if (!impl) return 0;
#ifdef ZIGINE_USE_SDL3
    if (impl->sdl_window) {
        return (uint64_t)SDL_GetProperty(SDL_GetWindowProperties(impl->sdl_window),
                                          "SDL.window.x11.window", nullptr);
    }
#endif
    return (uint64_t)impl;
}

} // extern "C"
