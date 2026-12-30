#version 450
#extension GL_KHR_vulkan_glsl : enable

// Grid fragment shader: infinite grid pattern with fade

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 frag_color;

void main() {
    vec2 uv = v_uv * 20.0;
    vec2 grid = abs(fract(uv - 0.5) - 0.5) / fwidth(uv);
    float line = min(grid.x, grid.y);
    float alpha = 1.0 - min(line, 1.0);
    alpha *= 0.3;

    vec3 col = vec3(0.5, 0.6, 0.8);
    frag_color = vec4(col, alpha);
}
