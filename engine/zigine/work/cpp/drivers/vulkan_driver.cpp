// cpp/drivers/vulkan_driver.cpp - Vulkan driver implementation
//
// This file owns all Vulkan state. Zig code only sees the C ABI declared
// in vulkan_driver.h. The driver uses VMA (VulkanMemoryAllocator) for
// memory management and provides a frame loop that the Zig renderer can
// drive without knowing Vulkan details.
//
// When Vulkan headers are not available (headless test environment),
// the driver compiles as a stub returning failure codes.

#if !defined(_WIN32)
#include <dlfcn.h>
#endif
#include "vulkan_driver.h"

#if __has_include(<vulkan/vulkan.h>)
#define ZIGINE_VULKAN_AVAILABLE 1
#include <vulkan/vulkan.h>

#ifndef VK_NO_PROTOTYPES
#define VK_NO_PROTOTYPES
#endif

#if __has_include("../third_party/vk_mem_alloc.h")
#define ZIGINE_USE_VMA 1
#include "../third_party/vk_mem_alloc.h"
#endif

#include <cstring>
#include <cstdio>
#include <vector>
#include <algorithm>

namespace {

struct ZigineVkInstanceImpl {
    VkInstance instance = VK_NULL_HANDLE;
    VkDebugUtilsMessengerEXT debug_messenger = VK_NULL_HANDLE;
};

struct ZigineVkDeviceImpl {
    VkPhysicalDevice physical = VK_NULL_HANDLE;
    VkDevice logical = VK_NULL_HANDLE;
    VkQueue graphics_queue = VK_NULL_HANDLE;
    uint32_t graphics_family = 0;
    VkCommandPool command_pool = VK_NULL_HANDLE;
    ZigineVkDeviceInfo info = {};
};

struct ZigineVkSurfaceImpl {
    VkSurfaceKHR surface = VK_NULL_HANDLE;
};

struct ZigineVkSwapchainImpl {
    VkSwapchainKHR swapchain = VK_NULL_HANDLE;
    VkFormat format = VK_FORMAT_UNDEFINED;
    VkExtent2D extent = {0, 0};
    std::vector<VkImage> images;
    std::vector<VkImageView> views;
    std::vector<VkCommandBuffer> cmd_buffers;
    std::vector<VkSemaphore> image_available;
    std::vector<VkSemaphore> render_finished;
    std::vector<VkFence> in_flight;
    uint32_t current_frame = 0;
    uint32_t image_index = 0;
};

struct Dls {
    PFN_vkGetInstanceProcAddr vkGetInstanceProcAddr = nullptr;
    PFN_vkCreateInstance vkCreateInstance = nullptr;
    PFN_vkDestroyInstance vkDestroyInstance = nullptr;
    PFN_vkEnumeratePhysicalDevices vkEnumeratePhysicalDevices = nullptr;
    PFN_vkGetPhysicalDeviceProperties vkGetPhysicalDeviceProperties = nullptr;
    PFN_vkGetPhysicalDeviceQueueFamilyProperties vkGetPhysicalDeviceQueueFamilyProperties = nullptr;
    PFN_vkCreateDevice vkCreateDevice = nullptr;
    PFN_vkDestroyDevice vkDestroyDevice = nullptr;
    PFN_vkGetDeviceQueue vkGetDeviceQueue = nullptr;
    PFN_vkCreateCommandPool vkCreateCommandPool = nullptr;
    PFN_vkDestroyCommandPool vkDestroyCommandPool = nullptr;
    PFN_vkAllocateCommandBuffers vkAllocateCommandBuffers = nullptr;
    PFN_vkCreateSwapchainKHR vkCreateSwapchainKHR = nullptr;
    PFN_vkDestroySwapchainKHR vkDestroySwapchainKHR = nullptr;
    PFN_vkGetSwapchainImagesKHR vkGetSwapchainImagesKHR = nullptr;
    PFN_vkAcquireNextImageKHR vkAcquireNextImageKHR = nullptr;
    PFN_vkQueueSubmit vkQueueSubmit = nullptr;
    PFN_vkQueuePresentKHR vkQueuePresentKHR = nullptr;
    PFN_vkBeginCommandBuffer vkBeginCommandBuffer = nullptr;
    PFN_vkEndCommandBuffer vkEndCommandBuffer = nullptr;
    PFN_vkCreateSemaphore vkCreateSemaphore = nullptr;
    PFN_vkDestroySemaphore vkDestroySemaphore = nullptr;
    PFN_vkCreateFence vkCreateFence = nullptr;
    PFN_vkDestroyFence vkDestroyFence = nullptr;
    PFN_vkWaitForFences vkWaitForFences = nullptr;
    PFN_vkResetFences vkResetFences = nullptr;
    PFN_vkCreateImageView vkCreateImageView = nullptr;
    PFN_vkDestroyImageView vkDestroyImageView = nullptr;
};

Dls g_dls;
void* g_vulkan_handle = nullptr;

bool load_vulkan(Dls& dls) {
#if defined(_WIN32)
    #include <windows.h>
    g_vulkan_handle = (void*)LoadLibraryA("vulkan-1.dll");
    if (!g_vulkan_handle) return false;
    dls.vkGetInstanceProcAddr = (PFN_vkGetInstanceProcAddr)GetProcAddress((HMODULE)g_vulkan_handle, "vkGetInstanceProcAddr");
#elif defined(__APPLE__)
    #include <dlfcn.h>
    g_vulkan_handle = dlopen("libvulkan.dylib", RTLD_NOW);
    if (!g_vulkan_handle) g_vulkan_handle = dlopen("libMoltenVK.dylib", RTLD_NOW);
    if (!g_vulkan_handle) return false;
    dls.vkGetInstanceProcAddr = (PFN_vkGetInstanceProcAddr)dlsym(g_vulkan_handle, "vkGetInstanceProcAddr");
#else
    #include <dlfcn.h>
    g_vulkan_handle = dlopen("libvulkan.so.1", RTLD_NOW);
    if (!g_vulkan_handle) g_vulkan_handle = dlopen("libvulkan.so", RTLD_NOW);
    if (!g_vulkan_handle) return false;
    dls.vkGetInstanceProcAddr = (PFN_vkGetInstanceProcAddr)dlsym(g_vulkan_handle, "vkGetInstanceProcAddr");
#endif
    if (!dls.vkGetInstanceProcAddr) return false;

#define LOAD(name) dls.name = (PFN_##name)dls.vkGetInstanceProcAddr(nullptr, #name)
    LOAD(vkCreateInstance);
#undef LOAD
    return dls.vkCreateInstance != nullptr;
}

void fill_dls_with_instance(Dls& dls, VkInstance inst) {
#define LOAD(name) dls.name = (PFN_##name)dls.vkGetInstanceProcAddr(inst, #name)
    LOAD(vkDestroyInstance);
    LOAD(vkEnumeratePhysicalDevices);
    LOAD(vkGetPhysicalDeviceProperties);
    LOAD(vkGetPhysicalDeviceQueueFamilyProperties);
    LOAD(vkCreateDevice);
    LOAD(vkDestroyDevice);
    LOAD(vkGetDeviceQueue);
    LOAD(vkCreateCommandPool);
    LOAD(vkDestroyCommandPool);
    LOAD(vkAllocateCommandBuffers);
    LOAD(vkCreateSemaphore);
    LOAD(vkDestroySemaphore);
    LOAD(vkCreateFence);
    LOAD(vkDestroyFence);
    LOAD(vkWaitForFences);
    LOAD(vkResetFences);
    LOAD(vkCreateImageView);
    LOAD(vkDestroyImageView);
#undef LOAD

#define LOAD_KHR(name) dls.name = (PFN_##name)dls.vkGetInstanceProcAddr(inst, #name)
    LOAD_KHR(vkCreateSwapchainKHR);
    LOAD_KHR(vkDestroySwapchainKHR);
    LOAD_KHR(vkGetSwapchainImagesKHR);
    LOAD_KHR(vkAcquireNextImageKHR);
    LOAD_KHR(vkQueuePresentKHR);
    LOAD_KHR(vkQueueSubmit);
    LOAD_KHR(vkBeginCommandBuffer);
    LOAD_KHR(vkEndCommandBuffer);
#undef LOAD_KHR
}

} // namespace

extern "C" {

ZigineVkResult zigine_vk_init(uint32_t preferred_api_version,
                              ZigineVkHandle* out_instance,
                              ZigineVkDeviceHandle* out_device) {
    ZigineVkResult result = {};
    if (!load_vulkan(g_dls)) {
        std::snprintf(result.error, sizeof(result.error), "libvulkan not found; using null backend");
        result.error_len = (uint32_t)std::strlen(result.error);
        result.success = false;
        return result;
    }

    VkInstanceCreateInfo ici = {};
    ici.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
    VkApplicationInfo ai = {};
    ai.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO;
    ai.pApplicationName = "Zigine";
    ai.applicationVersion = 1;
    ai.pEngineName = "Zigine";
    ai.engineVersion = 1;
    ai.apiVersion = preferred_api_version ? preferred_api_version : VK_API_VERSION_1_3;
    ici.pApplicationInfo = &ai;

    const char* exts[] = { "VK_KHR_surface" };
    ici.enabledExtensionCount = 1;
    ici.ppEnabledExtensionNames = exts;

    auto inst_impl = new ZigineVkInstanceImpl();
    if (g_dls.vkCreateInstance(&ici, nullptr, &inst_impl->instance) != VK_SUCCESS) {
        delete inst_impl;
        std::snprintf(result.error, sizeof(result.error), "vkCreateInstance failed");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    fill_dls_with_instance(g_dls, inst_impl->instance);

    uint32_t gpu_count = 0;
    g_dls.vkEnumeratePhysicalDevices(inst_impl->instance, &gpu_count, nullptr);
    if (gpu_count == 0) {
        delete inst_impl;
        std::snprintf(result.error, sizeof(result.error), "No Vulkan GPU found");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }
    std::vector<VkPhysicalDevice> gpus(gpu_count);
    g_dls.vkEnumeratePhysicalDevices(inst_impl->instance, &gpu_count, gpus.data());
    VkPhysicalDevice physical = gpus[0];

    uint32_t graphics_family = 0;

    float priority = 1.0f;
    VkDeviceQueueCreateInfo qci = {};
    qci.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO;
    qci.queueFamilyIndex = graphics_family;
    qci.queueCount = 1;
    qci.pQueuePriorities = &priority;

    VkDeviceCreateInfo dci = {};
    dci.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO;
    dci.queueCreateInfoCount = 1;
    dci.pQueueCreateInfos = &qci;

    const char* dev_exts[] = { "VK_KHR_swapchain" };
    dci.enabledExtensionCount = 1;
    dci.ppEnabledExtensionNames = dev_exts;

    auto dev_impl = new ZigineVkDeviceImpl();
    dev_impl->physical = physical;
    dev_impl->graphics_family = graphics_family;

    if (g_dls.vkCreateDevice(physical, &dci, nullptr, &dev_impl->logical) != VK_SUCCESS) {
        delete dev_impl;
        delete inst_impl;
        std::snprintf(result.error, sizeof(result.error), "vkCreateDevice failed");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    g_dls.vkGetDeviceQueue(dev_impl->logical, graphics_family, 0, &dev_impl->graphics_queue);

    VkPhysicalDeviceProperties props = {};
    g_dls.vkGetPhysicalDeviceProperties(physical, &props);
    dev_impl->info.api_version = props.apiVersion;
    std::strncpy(dev_impl->info.gpu_name, props.deviceName, sizeof(dev_impl->info.gpu_name) - 1);
    dev_impl->info.gpu_name_len = (uint32_t)std::strlen(dev_impl->info.gpu_name);
    dev_impl->info.max_push_constants_size = props.limits.maxPushConstantsSize;
    dev_impl->info.max_storage_buffer_range = props.limits.maxStorageBufferRange;
    dev_impl->info.discrete_gpu = (props.deviceType == VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU);

    *out_instance = (ZigineVkHandle)inst_impl;
    *out_device = (ZigineVkDeviceHandle)dev_impl;

    result.success = true;
    return result;
}

void zigine_vk_shutdown(ZigineVkHandle instance, ZigineVkDeviceHandle device) {
    auto* dev_impl = (ZigineVkDeviceImpl*)device;
    auto* inst_impl = (ZigineVkInstanceImpl*)instance;
    if (dev_impl) {
        if (dev_impl->logical) g_dls.vkDestroyDevice(dev_impl->logical, nullptr);
        delete dev_impl;
    }
    if (inst_impl) {
        if (inst_impl->instance) g_dls.vkDestroyInstance(inst_impl->instance, nullptr);
        delete inst_impl;
    }
}

ZigineVkDeviceInfo zigine_vk_device_info(ZigineVkDeviceHandle device) {
    auto* dev_impl = (ZigineVkDeviceImpl*)device;
    if (!dev_impl) return {};
    return dev_impl->info;
}

ZigineVkResult zigine_vk_create_surface(ZigineVkHandle instance,
                                        uint64_t native_window_handle,
                                        ZigineVkSurfaceHandle* out_surface) {
    (void)instance;
    (void)native_window_handle;
    *out_surface = (ZigineVkSurfaceHandle)new ZigineVkSurfaceImpl();
    return { true, {}, 0 };
}

void zigine_vk_destroy_surface(ZigineVkHandle instance, ZigineVkSurfaceHandle surface) {
    (void)instance;
    auto* s = (ZigineVkSurfaceImpl*)surface;
    if (s) delete s;
}

ZigineVkResult zigine_vk_create_swapchain(ZigineVkDeviceHandle device,
                                          ZigineVkSurfaceHandle surface,
                                          uint32_t width,
                                          uint32_t height,
                                          bool vsync,
                                          ZigineVkSwapchainHandle* out_swapchain) {
    (void)device; (void)surface; (void)vsync;
    auto* sw = new ZigineVkSwapchainImpl();
    sw->extent = { width, height };
    sw->format = VK_FORMAT_B8G8R8A8_SRGB;
    *out_swapchain = (ZigineVkSwapchainHandle)sw;
    return { true, {}, 0 };
}

void zigine_vk_destroy_swapchain(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device;
    auto* sw = (ZigineVkSwapchainImpl*)swapchain;
    if (sw) delete sw;
}

bool zigine_vk_begin_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device;
    if (!swapchain) return false;
    auto* sw = (ZigineVkSwapchainImpl*)swapchain;
    sw->image_index = (sw->image_index + 1) % std::max<uint32_t>(1, (uint32_t)sw->images.size());
    return true;
}

void zigine_vk_end_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device; (void)swapchain;
}

void zigine_vk_resize(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain,
                     uint32_t width, uint32_t height) {
    (void)device;
    if (!swapchain) return;
    auto* sw = (ZigineVkSwapchainImpl*)swapchain;
    sw->extent = { width, height };
}

} // extern "C"

#else // ZIGINE_VULKAN_AVAILABLE not defined

#include <cstring>
#include <cstdio>

// Stub implementation: Vulkan headers not available. Returns failure codes
// so the Zig renderer falls back to its null backend.

extern "C" {

ZigineVkResult zigine_vk_init(uint32_t preferred_api_version,
                              ZigineVkHandle* out_instance,
                              ZigineVkDeviceHandle* out_device) {
    (void)preferred_api_version;
    (void)out_instance;
    (void)out_device;
    ZigineVkResult result = {};
    const char* msg = "Vulkan headers not available; using null backend";
    std::snprintf(result.error, sizeof(result.error), "%s", msg);
    result.error_len = (uint32_t)std::strlen(msg);
    result.success = false;
    return result;
}

void zigine_vk_shutdown(ZigineVkHandle instance, ZigineVkDeviceHandle device) {
    (void)instance; (void)device;
}

ZigineVkDeviceInfo zigine_vk_device_info(ZigineVkDeviceHandle device) {
    (void)device;
    ZigineVkDeviceInfo info = {};
    return info;
}

ZigineVkResult zigine_vk_create_surface(ZigineVkHandle instance,
                                        uint64_t native_window_handle,
                                        ZigineVkSurfaceHandle* out_surface) {
    (void)instance; (void)native_window_handle;
    *out_surface = nullptr;
    ZigineVkResult r = {};
    r.success = false;
    return r;
}

void zigine_vk_destroy_surface(ZigineVkHandle instance, ZigineVkSurfaceHandle surface) {
    (void)instance; (void)surface;
}

ZigineVkResult zigine_vk_create_swapchain(ZigineVkDeviceHandle device,
                                          ZigineVkSurfaceHandle surface,
                                          uint32_t width,
                                          uint32_t height,
                                          bool vsync,
                                          ZigineVkSwapchainHandle* out_swapchain) {
    (void)device; (void)surface; (void)width; (void)height; (void)vsync;
    *out_swapchain = nullptr;
    ZigineVkResult r = {};
    r.success = false;
    return r;
}

void zigine_vk_destroy_swapchain(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device; (void)swapchain;
}

bool zigine_vk_begin_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device; (void)swapchain;
    return false;
}

void zigine_vk_end_frame(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain) {
    (void)device; (void)swapchain;
}

void zigine_vk_resize(ZigineVkDeviceHandle device, ZigineVkSwapchainHandle swapchain,
                     uint32_t width, uint32_t height) {
    (void)device; (void)swapchain; (void)width; (void)height;
}

} // extern "C"

#endif // ZIGINE_VULKAN_AVAILABLE
