// cpp/utils/mesh_loader.h - Mesh loader C ABI (wraps tinyobjloader)
#pragma once
#include <stdint.h>
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

// Layout must match zigine.Mesh's LoadedMesh struct in src/asset/mesh_loader.zig
struct ZigineVertex {
    float position[3];
    float normal[3];
    float uv[2];
    float color[4];
};

struct ZigineLoadedMesh {
    ZigineVertex* vertices;
    uint32_t vertex_count;
    uint32_t* indices;
    uint32_t index_count;
    float bounds_min[3];
    float bounds_max[3];
};

bool zigine_mesh_load_obj(const char* path, ZigineLoadedMesh* out_mesh);
void zigine_mesh_free(ZigineLoadedMesh* mesh);

#ifdef __cplusplus
}
#endif
