// cpp/drivers/vulkan_driver.h - Vulkan driver C ABI for Zig
//
// The driver is the *only* place that #includes <vulkan/vulkan.h>.
// Zig code calls these functions; never talks to Vulkan directly.

#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ZigineVkInstance* ZigineVkHandle;
typedef struct ZigineVkSurface* ZigineVkSurfaceHandle;
typedef struct ZigineVkDevice* ZigineVkDeviceHandle;
typedef struct ZigineVkSwapchain* ZigineVkSwapchainHandle;

typedef struct {
    bool success;
    char error[256];
    uint32_t error_len;
} ZigineVkResult;

typedef struct {
    uint32_t api_version;
    char gpu_name[256];
    uint32_t gpu_name_len;
    uint32_t max_push_constants_size;
    uint32_t max_storage_buffer_range;
    bool discrete_gpu;
} ZigineVkDeviceInfo;

// --- Instance / Device ---
ZigineVkResult zigine_vk_init(uint32_t preferred_api_version,
                              ZigineVkHandle* out_instance,
                              ZigineVkDeviceHandle* out_device);
void zigine_vk_shutdown(ZigineVkHandle instance, ZigineVkDeviceHandle device);
ZigineVkDeviceInfo zigine_vk_device_info(ZigineVkDeviceHandle device);

// --- Surface (created from an SDL3 window, see sdl_driver.cpp) ---
ZigineVkResult zigine_vk_create_surface(ZigineVkHandle inst,
                                        uint64_t native_window_handle,
                                        ZigineVkSurfaceHandle* out_surface);
void zigine_vk_destroy_surface(ZigineVkHandle inst, ZigineVkSurfaceHandle surface);

// --- Swapchain ---
typedef struct {
    uint32_t width;
    uint32_t height;
    uint32_t image_count;
    uint32_t format; // ZiginePixelFormat
} ZigineVkSwapchainInfo;

ZigineVkResult zigine_vk_create_swapchain(ZigineVkDeviceHandle device,
                                          ZigineVkSurfaceHandle surface,
                                          uint32_t width,
                                          uint32_t height,
                                          bool vsync,
                                          ZigineVkSwapchainHandle* out_swapchain);
void zigine_vk_destroy_swapchain(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain);

// --- Frame ---
bool zigine_vk_begin_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain);
void zigine_vk_end_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain);
void zigine_vk_resize(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain,
                      uint32_t width, uint32_t height);

#ifdef __cplusplus
}
#endif
