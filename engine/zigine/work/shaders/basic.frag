#version 450
#extension GL_KHR_vulkan_glsl : enable

// Fragment shader: simple lit + vertex color

layout(location = 0) in vec3 v_normal;
layout(location = 1) in vec2 v_uv;
layout(location = 2) in vec4 v_color;
layout(location = 3) in vec3 v_world_pos;

layout(location = 0) out vec4 frag_color;

layout(set = 0, binding = 0) uniform FrameUbo {
    mat4 view_proj;
    float time;
    vec3 _pad;
} frame;

void main() {
    vec3 N = normalize(v_normal);
    vec3 L = normalize(vec3(0.5, 1.0, 0.3));
    float diff = max(dot(N, L), 0.0);
    float ambient = 0.25;

    vec3 base = v_color.rgb;
    vec3 col = base * (ambient + diff * 0.75);
    frag_color = vec4(col, v_color.a);
}
