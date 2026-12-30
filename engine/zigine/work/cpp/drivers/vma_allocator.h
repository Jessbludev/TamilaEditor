// cpp/drivers/vma_allocator.h - VMA C ABI for Zig
//
// Wraps VulkanMemoryAllocator (VMA) to provide automatic GPU memory management
// for Vulkan. When VMA / Vulkan headers are not available, all functions
// return failure codes so the engine falls back to its null backend.

#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ZigineVmaAllocator* ZigineVmaAllocatorHandle;
typedef struct ZigineVmaAllocation* ZigineVmaAllocationHandle;

typedef struct {
    bool success;
    char error[256];
    uint32_t error_len;
} ZigineVmaResult;

typedef struct {
    uint64_t device_local_bytes_used;
    uint64_t host_visible_bytes_used;
    uint64_t total_bytes_used;
    uint64_t total_block_count;
} ZigineVmaStats;

// Buffer creation
typedef struct {
    uint64_t size;
    uint32_t usage_flags;        // VkBufferUsageFlags
    uint32_t memory_usage;       // 0=GPU_ONLY, 1=CPU_ONLY, 2=CPU_TO_GPU, 3=GPU_TO_CPU
    uint32_t sharing_mode;       // 0=EXCLUSIVE, 1=CONCURRENT
    uint32_t queue_family_count;
    const uint32_t* queue_family_indices;
} ZigineVmaBufferCreateInfo;

typedef struct {
    uint64_t buffer_handle;       // VkBuffer (cast)
    uint64_t allocation_handle;   // VmaAllocation (cast)
    uint64_t mapped_data;         // pointer if persistently mapped, else 0
    uint64_t allocation_size;
} ZigineVmaBufferInfo;

// Image creation
typedef struct {
    uint32_t image_type;          // 1=1D, 2=2D, 3=3D
    uint32_t format;
    uint32_t width;
    uint32_t height;
    uint32_t depth;
    uint32_t mip_levels;
    uint32_t array_layers;
    uint32_t usage_flags;         // VkImageUsageFlags
    uint32_t memory_usage;
} ZigineVmaImageCreateInfo;

typedef struct {
    uint64_t image_handle;        // VkImage (cast)
    uint64_t allocation_handle;
    uint64_t allocation_size;
} ZigineVmaImageInfo;

// Allocator lifecycle
ZigineVmaResult zigine_vma_create_allocator(uint64_t vulkan_instance,
                                            uint64_t physical_device,
                                            uint64_t device,
                                            ZigineVmaAllocatorHandle* out);
void zigine_vma_destroy_allocator(ZigineVmaAllocatorHandle allocator);

// Buffer
ZigineVmaResult zigine_vma_create_buffer(ZigineVmaAllocatorHandle allocator,
                                         const ZigineVmaBufferCreateInfo* ci,
                                         ZigineVmaBufferInfo* out);
void zigine_vma_destroy_buffer(ZigineVmaAllocatorHandle allocator,
                               uint64_t buffer_handle,
                               uint64_t allocation_handle);

// Image
ZigineVmaResult zigine_vma_create_image(ZigineVmaAllocatorHandle allocator,
                                        const ZigineVmaImageCreateInfo* ci,
                                        ZigineVmaImageInfo* out);
void zigine_vma_destroy_image(ZigineVmaAllocatorHandle allocator,
                              uint64_t image_handle,
                              uint64_t allocation_handle);

// Mapping
ZigineVmaResult zigine_vma_map_memory(ZigineVmaAllocatorHandle allocator,
                                     uint64_t allocation_handle,
                                     void** out_ptr);
ZigineVmaResult zigine_vma_unmap_memory(ZigineVmaAllocatorHandle allocator,
                                        uint64_t allocation_handle);

// Stats
ZigineVmaStats zigine_vma_get_stats(ZigineVmaAllocatorHandle allocator);

#ifdef __cplusplus
}
#endif
