#version 450
#extension GL_KHR_vulkan_glsl : enable

// Vertex shader: basic MVP transform with position+normal+uv+color vertex

layout(location = 0) in vec3 in_position;
layout(location = 1) in vec3 in_normal;
layout(location = 2) in vec2 in_uv;
layout(location = 3) in vec4 in_color;

layout(location = 0) out vec3 v_normal;
layout(location = 1) out vec2 v_uv;
layout(location = 2) out vec4 v_color;
layout(location = 3) out vec3 v_world_pos;

layout(set = 0, binding = 0) uniform FrameUbo {
    mat4 view_proj;
    float time;
    float _pad[3];
} frame;

layout(push_constant) uniform Push {
    mat4 model;
} push;

void main() {
    vec4 world = push.model * vec4(in_position, 1.0);
    gl_Position = frame.view_proj * world;
    v_world_pos = world.xyz;
    v_normal = mat3(push.model) * in_normal;
    v_uv = in_uv;
    v_color = in_color;
}
