// cpp/drivers/vma_allocator.cpp - VMA wrapper implementation
//
// Wraps VulkanMemoryAllocator (https://github.com/GPUOpen-LibrariesAndSDK/VulkanMemoryAllocator)
// to provide automatic GPU memory allocation for Vulkan. When VMA or Vulkan
// headers are not available, returns failure so the engine falls back.

#include "vma_allocator.h"

#if __has_include(<vulkan/vulkan.h>) && __has_include(<vk_mem_alloc.h>)
#define ZIGINE_VMA_AVAILABLE 1

#ifndef VK_NO_PROTOTYPES
#define VK_NO_PROTOTYPES
#endif

#include <vulkan/vulkan.h>
#include <vk_mem_alloc.h>

#include <cstring>
#include <cstdio>

struct ZigineVmaAllocator {
    VmaAllocator handle = VK_NULL_HANDLE;
};

struct ZigineVmaAllocation {
    VmaAllocation handle = VK_NULL_HANDLE;
};

static VmaMemoryUsage map_memory_usage(uint32_t mu) {
    switch (mu) {
        case 0: return VMA_MEMORY_USAGE_GPU_ONLY;
        case 1: return VMA_MEMORY_USAGE_CPU_ONLY;
        case 2: return VMA_MEMORY_USAGE_CPU_TO_GPU;
        case 3: return VMA_MEMORY_USAGE_GPU_TO_CPU;
        default: return VMA_MEMORY_USAGE_GPU_ONLY;
    }
}

extern "C" {

ZigineVmaResult zigine_vma_create_allocator(uint64_t vulkan_instance,
                                            uint64_t physical_device,
                                            uint64_t device,
                                            ZigineVmaAllocatorHandle* out) {
    ZigineVmaResult result = {};
    auto* impl = new ZigineVmaAllocator();

    VmaAllocatorCreateInfo ci = {};
    ci.instance = (VkInstance)vulkan_instance;
    ci.physicalDevice = (VkPhysicalDevice)physical_device;
    ci.device = (VkDevice)device;
    ci.vulkanApiVersion = VK_API_VERSION_1_3;

    VkResult r = vmaCreateAllocator(&ci, &impl->handle);
    if (r != VK_SUCCESS) {
        std::snprintf(result.error, sizeof(result.error), "vmaCreateAllocator failed: %d", (int)r);
        result.error_len = (uint32_t)std::strlen(result.error);
        delete impl;
        return result;
    }

    *out = (ZigineVmaAllocatorHandle)impl;
    result.success = true;
    return result;
}

void zigine_vma_destroy_allocator(ZigineVmaAllocatorHandle allocator) {
    if (!allocator) return;
    auto* impl = (ZigineVmaAllocator*)allocator;
    if (impl->handle) vmaDestroyAllocator(impl->handle);
    delete impl;
}

ZigineVmaResult zigine_vma_create_buffer(ZigineVmaAllocatorHandle allocator,
                                         const ZigineVmaBufferCreateInfo* ci,
                                         ZigineVmaBufferInfo* out) {
    ZigineVmaResult result = {};
    if (!allocator || !ci || !out) {
        std::snprintf(result.error, sizeof(result.error), "null argument");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    auto* impl = (ZigineVmaAllocator*)allocator;

    VkBufferCreateInfo bci = {};
    bci.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO;
    bci.size = ci->size;
    bci.usage = ci->usage_flags;
    bci.sharingMode = (VkSharingMode)ci->sharing_mode;
    if (ci->sharing_mode == 1 && ci->queue_family_count > 0) {
        bci.queueFamilyIndexCount = ci->queue_family_count;
        bci.pQueueFamilyIndices = ci->queue_family_indices;
    }

    VmaAllocationCreateInfo aci = {};
    aci.usage = map_memory_usage(ci->memory_usage);
    aci.flags = VMA_ALLOCATION_CREATE_MAPPED_BIT;  // persistent mapping when possible

    VkBuffer buffer = VK_NULL_HANDLE;
    VmaAllocation allocation = VK_NULL_HANDLE;
    VmaAllocationInfo info = {};

    VkResult r = vmaCreateBuffer(impl->handle, &bci, &aci, &buffer, &allocation, &info);
    if (r != VK_SUCCESS) {
        std::snprintf(result.error, sizeof(result.error), "vmaCreateBuffer failed: %d", (int)r);
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    out->buffer_handle = (uint64_t)buffer;
    out->allocation_handle = (uint64_t)allocation;
    out->mapped_data = (uint64_t)info.pMappedData;
    out->allocation_size = info.size;

    result.success = true;
    return result;
}

void zigine_vma_destroy_buffer(ZigineVmaAllocatorHandle allocator,
                               uint64_t buffer_handle,
                               uint64_t allocation_handle) {
    if (!allocator) return;
    auto* impl = (ZigineVmaAllocator*)allocator;
    vmaDestroyBuffer(impl->handle, (VkBuffer)buffer_handle, (VmaAllocation)allocation_handle);
}

ZigineVmaResult zigine_vma_create_image(ZigineVmaAllocatorHandle allocator,
                                        const ZigineVmaImageCreateInfo* ci,
                                        ZigineVmaImageInfo* out) {
    ZigineVmaResult result = {};
    if (!allocator || !ci || !out) {
        std::snprintf(result.error, sizeof(result.error), "null argument");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    auto* impl = (ZigineVmaAllocator*)allocator;

    VkImageCreateInfo ici = {};
    ici.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO;
    ici.imageType = (VkImageType)ci->image_type;
    ici.format = (VkFormat)ci->format;
    ici.extent.width = ci->width;
    ici.extent.height = ci->height;
    ici.extent.depth = ci->depth;
    ici.mipLevels = ci->mip_levels;
    ici.arrayLayers = ci->array_layers;
    ici.samples = VK_SAMPLE_COUNT_1_BIT;
    ici.tiling = VK_IMAGE_TILING_OPTIMAL;
    ici.usage = ci->usage_flags;
    ici.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    ici.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;

    VmaAllocationCreateInfo aci = {};
    aci.usage = map_memory_usage(ci->memory_usage);

    VkImage image = VK_NULL_HANDLE;
    VmaAllocation allocation = VK_NULL_HANDLE;
    VmaAllocationInfo info = {};

    VkResult r = vmaCreateImage(impl->handle, &ici, &aci, &image, &allocation, &info);
    if (r != VK_SUCCESS) {
        std::snprintf(result.error, sizeof(result.error), "vmaCreateImage failed: %d", (int)r);
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }

    out->image_handle = (uint64_t)image;
    out->allocation_handle = (uint64_t)allocation;
    out->allocation_size = info.size;

    result.success = true;
    return result;
}

void zigine_vma_destroy_image(ZigineVmaAllocatorHandle allocator,
                              uint64_t image_handle,
                              uint64_t allocation_handle) {
    if (!allocator) return;
    auto* impl = (ZigineVmaAllocator*)allocator;
    vmaDestroyImage(impl->handle, (VkImage)image_handle, (VmaAllocation)allocation_handle);
}

ZigineVmaResult zigine_vma_map_memory(ZigineVmaAllocatorHandle allocator,
                                       uint64_t allocation_handle,
                                       void** out_ptr) {
    ZigineVmaResult result = {};
    if (!allocator) {
        std::snprintf(result.error, sizeof(result.error), "null allocator");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }
    auto* impl = (ZigineVmaAllocator*)allocator;
    void* p = nullptr;
    VkResult r = vmaMapMemory(impl->handle, (VmaAllocation)allocation_handle, &p);
    if (r != VK_SUCCESS) {
        std::snprintf(result.error, sizeof(result.error), "vmaMapMemory failed: %d", (int)r);
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }
    *out_ptr = p;
    result.success = true;
    return result;
}

ZigineVmaResult zigine_vma_unmap_memory(ZigineVmaAllocatorHandle allocator,
                                        uint64_t allocation_handle) {
    ZigineVmaResult result = {};
    if (!allocator) {
        std::snprintf(result.error, sizeof(result.error), "null allocator");
        result.error_len = (uint32_t)std::strlen(result.error);
        return result;
    }
    auto* impl = (ZigineVmaAllocator*)allocator;
    vmaUnmapMemory(impl->handle, (VmaAllocation)allocation_handle);
    result.success = true;
    return result;
}

ZigineVmaStats zigine_vma_get_stats(ZigineVmaAllocatorHandle allocator) {
    ZigineVmaStats stats = {0, 0, 0, 0};
    if (!allocator) return stats;
    auto* impl = (ZigineVmaAllocator*)allocator;

    VmaTotalStatistics ts = {};
    vmaCalculateStatistics(impl->handle, &ts);

    // Sum across all memory types
    stats.total_block_count = ts.total.statistics.blockCount;
    stats.total_bytes_used = ts.total.statistics.allocationBytes;
    return stats;
}

} // extern "C"

#else // VMA not available

#include <cstring>
#include <cstdio>

extern "C" {

ZigineVmaResult zigine_vma_create_allocator(uint64_t vulkan_instance,
                                            uint64_t physical_device,
                                            uint64_t device,
                                            ZigineVmaAllocatorHandle* out) {
    (void)vulkan_instance; (void)physical_device; (void)device; (void)out;
    ZigineVmaResult r = {};
    const char* msg = "VMA not available (vendored under cpp/third_party/)";
    std::snprintf(r.error, sizeof(r.error), "%s", msg);
    r.error_len = (uint32_t)std::strlen(msg);
    r.success = false;
    return r;
}

void zigine_vma_destroy_allocator(ZigineVmaAllocatorHandle allocator) {
    (void)allocator;
}

ZigineVmaResult zigine_vma_create_buffer(ZigineVmaAllocatorHandle allocator,
                                         const ZigineVmaBufferCreateInfo* ci,
                                         ZigineVmaBufferInfo* out) {
    (void)allocator; (void)ci; (void)out;
    ZigineVmaResult r = {};
    const char* msg = "VMA not available";
    std::snprintf(r.error, sizeof(r.error), "%s", msg);
    r.error_len = (uint32_t)std::strlen(msg);
    return r;
}

void zigine_vma_destroy_buffer(ZigineVmaAllocatorHandle allocator,
                               uint64_t buffer_handle,
                               uint64_t allocation_handle) {
    (void)allocator; (void)buffer_handle; (void)allocation_handle;
}

ZigineVmaResult zigine_vma_create_image(ZigineVmaAllocatorHandle allocator,
                                        const ZigineVmaImageCreateInfo* ci,
                                        ZigineVmaImageInfo* out) {
    (void)allocator; (void)ci; (void)out;
    ZigineVmaResult r = {};
    const char* msg = "VMA not available";
    std::snprintf(r.error, sizeof(r.error), "%s", msg);
    r.error_len = (uint32_t)std::strlen(msg);
    return r;
}

void zigine_vma_destroy_image(ZigineVmaAllocatorHandle allocator,
                              uint64_t image_handle,
                              uint64_t allocation_handle) {
    (void)allocator; (void)image_handle; (void)allocation_handle;
}

ZigineVmaResult zigine_vma_map_memory(ZigineVmaAllocatorHandle allocator,
                                       uint64_t allocation_handle,
                                       void** out_ptr) {
    (void)allocator; (void)allocation_handle; (void)out_ptr;
    ZigineVmaResult r = {};
    const char* msg = "VMA not available";
    std::snprintf(r.error, sizeof(r.error), "%s", msg);
    r.error_len = (uint32_t)std::strlen(msg);
    return r;
}

ZigineVmaResult zigine_vma_unmap_memory(ZigineVmaAllocatorHandle allocator,
                                        uint64_t allocation_handle) {
    (void)allocator; (void)allocation_handle;
    ZigineVmaResult r = {};
    return r;
}

ZigineVmaStats zigine_vma_get_stats(ZigineVmaAllocatorHandle allocator) {
    (void)allocator;
    return ZigineVmaStats{0, 0, 0, 0};
}

} // extern "C"

#endif // VMA_AVAILABLE
