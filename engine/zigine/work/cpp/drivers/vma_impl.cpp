// cpp/drivers/vma_impl.cpp - VMA implementation TU
//
// This TU compiles vk_mem_alloc.h with VMA_IMPLEMENTATION defined.
// Build separately so the rest of the code can just include the header.

#define VMA_IMPLEMENTATION
#define VMA_STATIC_VULKAN_FUNCTIONS 0
#define VMA_DYNAMIC_VULKAN_FUNCTIONS 0

#if __has_include("../third_party/vk_mem_alloc.h")
#include "../third_party/vk_mem_alloc.h"
#else
// No VMA available; this TU is effectively empty.
#endif
