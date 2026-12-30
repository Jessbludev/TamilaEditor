#version 450
#extension GL_KHR_vulkan_glsl : enable

// Grid vertex shader: full-screen quad in NDC

layout(location = 0) in vec2 in_position;
layout(location = 1) in vec2 in_uv;

layout(location = 0) out vec2 v_uv;

void main() {
    v_uv = in_uv;
    gl_Position = vec4(in_position, 0.0, 1.0);
}
