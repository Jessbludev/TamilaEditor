// cpp/drivers/sdl_driver.h - SDL3 platform driver C ABI for Zig
//
// The driver is the only place that #includes <SDL3/SDL.h>.
// Zig code calls these functions; never talks to SDL directly.

#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ZigineWindow ZigineWindowHandle;

typedef struct {
    uint8_t type;
    uint32_t a;
    uint32_t b;
    uint32_t c;
    uint32_t d;
} ZigineEvent;

typedef struct {
    uint32_t count;
    ZigineEvent events[64];
} ZigineEventBuf;

ZigineWindowHandle* zigine_sdl_create_window(const char* title, uint32_t w, uint32_t h, uint32_t flags);
void zigine_sdl_destroy_window(ZigineWindowHandle* w);
uint32_t zigine_sdl_poll_events(ZigineWindowHandle* w, ZigineEventBuf* out_buf);
void zigine_sdl_window_size(ZigineWindowHandle* w, uint32_t* out_w, uint32_t* out_h);
bool zigine_sdl_window_should_close(ZigineWindowHandle* w);
uint64_t zigine_sdl_get_win_handle(ZigineWindowHandle* w);

bool zigine_sdl_init(void);
void zigine_sdl_quit(void);

#ifdef __cplusplus
}
#endif
