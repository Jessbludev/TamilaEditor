#version 450
#extension GL_KHR_vulkan_glsl : enable

layout(location = 0) in vec3 in_position;
layout(location = 1) in vec4 in_color;

layout(location = 0) out vec4 v_color;

layout(set = 0, binding = 0) uniform FrameUbo {
    mat4 view_proj;
    float time;
    float _pad[3];
} frame;

layout(push_constant) uniform Push {
    mat4 model;
} push;

void main() {
    gl_Position = frame.view_proj * push.model * vec4(in_position, 1.0);
    v_color = in_color;
}
