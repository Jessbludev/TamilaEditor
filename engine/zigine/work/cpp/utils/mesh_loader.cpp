// cpp/utils/mesh_loader.cpp - tinyobjloader wrapper for OBJ loading
//
// Uses tinyobjloader (vendored under cpp/third_party/tinyobjloader.h) to
// load .obj files. Returns interleaved vertex data with normals, UVs,
// and a default white color per vertex.

#include "mesh_loader.h"

#if __has_include("../third_party/tinyobjloader.h")
#define TINYOBJLOADER_IMPLEMENTATION
#include "../third_party/tinyobjloader.h"
#define ZIGINE_HAVE_TINYOBJ 1
#endif

#include <cstdio>
#include <cstring>
#include <cstdlib>
#include <vector>
#include <cmath>

extern "C" {

bool zigine_mesh_load_obj(const char* path, ZigineLoadedMesh* out_mesh) {
    if (!path || !out_mesh) return false;
    std::memset(out_mesh, 0, sizeof(*out_mesh));

#ifdef ZIGINE_HAVE_TINYOBJ
    tinyobj::attrib_t attrib;
    std::vector<tinyobj::shape_t> shapes;
    std::vector<tinyobj::material_t> materials;
    std::string warn, err;

    if (!tinyobj::LoadObj(&attrib, &shapes, &materials, &warn, &err, path)) {
        std::fprintf(stderr, "tinyobj load failed: %s%s\n", warn.c_str(), err.c_str());
        return false;
    }

    // Build vertices
    std::vector<ZigineVertex> verts;
    std::vector<uint32_t> indices;
    float bmin[3] = {1e30f, 1e30f, 1e30f};
    float bmax[3] = {-1e30f, -1e30f, -1e30f};

    for (const auto& shape : shapes) {
        for (const auto& idx : shape.mesh.indices) {
            ZigineVertex v = {};
            if (idx.vertex_index >= 0 && (size_t)(idx.vertex_index * 3 + 2) < attrib.vertices.size()) {
                v.position[0] = attrib.vertices[idx.vertex_index * 3 + 0];
                v.position[1] = attrib.vertices[idx.vertex_index * 3 + 1];
                v.position[2] = attrib.vertices[idx.vertex_index * 3 + 2];
            }
            if (idx.normal_index >= 0 && (size_t)(idx.normal_index * 3 + 2) < attrib.normals.size()) {
                v.normal[0] = attrib.normals[idx.normal_index * 3 + 0];
                v.normal[1] = attrib.normals[idx.normal_index * 3 + 1];
                v.normal[2] = attrib.normals[idx.normal_index * 3 + 2];
            } else {
                v.normal[1] = 1.0f;
            }
            if (idx.texcoord_index >= 0 && (size_t)(idx.texcoord_index * 2 + 1) < attrib.texcoords.size()) {
                v.uv[0] = attrib.texcoords[idx.texcoord_index * 2 + 0];
                v.uv[1] = attrib.texcoords[idx.texcoord_index * 2 + 1];
            }
            v.color[0] = v.color[1] = v.color[2] = v.color[3] = 1.0f;

            for (int i = 0; i < 3; ++i) {
                if (v.position[i] < bmin[i]) bmin[i] = v.position[i];
                if (v.position[i] > bmax[i]) bmax[i] = v.position[i];
            }

            indices.push_back((uint32_t)verts.size());
            verts.push_back(v);
        }
    }

    if (verts.empty()) return false;

    out_mesh->vertices = (ZigineVertex*)std::malloc(verts.size() * sizeof(ZigineVertex));
    std::memcpy(out_mesh->vertices, verts.data(), verts.size() * sizeof(ZigineVertex));
    out_mesh->vertex_count = (uint32_t)verts.size();

    out_mesh->indices = (uint32_t*)std::malloc(indices.size() * sizeof(uint32_t));
    std::memcpy(out_mesh->indices, indices.data(), indices.size() * sizeof(uint32_t));
    out_mesh->index_count = (uint32_t)indices.size();

    for (int i = 0; i < 3; ++i) {
        out_mesh->bounds_min[i] = bmin[i];
        out_mesh->bounds_max[i] = bmax[i];
    }

    return true;
#else
    (void)path;
    return false;
#endif
}

void zigine_mesh_free(ZigineLoadedMesh* mesh) {
    if (!mesh) return;
    if (mesh->vertices) {
        std::free(mesh->vertices);
        mesh->vertices = nullptr;
    }
    if (mesh->indices) {
        std::free(mesh->indices);
        mesh->indices = nullptr;
    }
    mesh->vertex_count = 0;
    mesh->index_count = 0;
}

} // extern "C"
