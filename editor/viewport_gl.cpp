#define GL_GLEXT_PROTOTYPES
#include <GL/gl.h>
#include <GL/glext.h>
#include <cmath>
#include <cstdio>
#include "imgui.h"
#include "viewport_gl.h"
#define STB_IMAGE_IMPLEMENTATION
#define STBI_ONLY_PNG
#define STBI_ONLY_JPEG
#define STBI_MAX_DIMENSIONS 16384
#include "stb_image.h"

namespace {
struct Mesh { GLuint vao, vbo, ibo, tex; int nv, ni; float color[4]; };
Mesh meshes[256];
int mesh_count = 0;
GLuint prog, fbo, color_tex, depth_rb, white;
int fb_w = 0, fb_h = 0;

const char *vs = "#version 330 core\n"
"layout(location=0) in vec3 p; layout(location=1) in vec3 n; layout(location=2) in vec2 uv;"
"uniform mat4 mvp; out vec3 vn; out vec2 vuv;"
"void main(){ vn=n; vuv=uv; gl_Position=mvp*vec4(p,1.0); }";
const char *fs = "#version 330 core\n"
"in vec3 vn; in vec2 vuv; uniform sampler2D tex; uniform vec4 color; uniform vec3 light; out vec4 o;"
"void main(){ vec4 c=texture(tex,vuv)*color; if(c.a<0.3) discard;"
"float d=abs(dot(normalize(vn),light)); o=vec4(pow(c.rgb*(0.28+0.8*d),vec3(1.0/2.2)),1.0); }";

GLuint compile(GLenum type, const char *src) {
    GLuint s = glCreateShader(type);
    glShaderSource(s, 1, &src, nullptr);
    glCompileShader(s);
    GLint ok = 0;
    glGetShaderiv(s, GL_COMPILE_STATUS, &ok);
    if (!ok) { char log[512]; glGetShaderInfoLog(s, 512, nullptr, log); fprintf(stderr, "[viewport] %s\n", log); }
    return s;
}

void init() {
    if (prog) return;
    prog = glCreateProgram();
    glAttachShader(prog, compile(GL_VERTEX_SHADER, vs));
    glAttachShader(prog, compile(GL_FRAGMENT_SHADER, fs));
    glLinkProgram(prog);
    glGenFramebuffers(1, &fbo);
    glGenTextures(1, &color_tex);
    glGenRenderbuffers(1, &depth_rb);
    const unsigned char w[4] = {255, 255, 255, 255};
    white = tamila_vp_texture(w, 1, 1);
}

void resize(int w, int h) {
    if (w == fb_w && h == fb_h) return;
    fb_w = w; fb_h = h;
    glBindTexture(GL_TEXTURE_2D, color_tex);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, nullptr);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glBindRenderbuffer(GL_RENDERBUFFER, depth_rb);
    glRenderbufferStorage(GL_RENDERBUFFER, GL_DEPTH_COMPONENT24, w, h);
    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, color_tex, 0);
    glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_RENDERBUFFER, depth_rb);
}
} // namespace

extern "C" {
unsigned char *tamila_img_decode(const unsigned char *data, int len, int *w, int *h) {
    int n = 0;
    return stbi_load_from_memory(data, len, w, h, &n, 4);
}
void tamila_img_free(unsigned char *p) { stbi_image_free(p); }

unsigned tamila_vp_texture(const unsigned char *rgba, int w, int h) {
    GLuint t = 0;
    glGenTextures(1, &t);
    glBindTexture(GL_TEXTURE_2D, t);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_SRGB8_ALPHA8, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, rgba);
    glGenerateMipmap(GL_TEXTURE_2D);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR_MIPMAP_LINEAR);
    return t;
}

int tamila_vp_mesh(int nv, const unsigned *indices, int ni, unsigned texture, const float *color) {
    init();
    if (mesh_count == 256) return -1;
    Mesh &m = meshes[mesh_count];
    m.nv = nv; m.ni = ni; m.tex = texture ? texture : white;
    for (int i = 0; i < 4; i++) m.color[i] = color[i];
    glGenVertexArrays(1, &m.vao);
    glBindVertexArray(m.vao);
    glGenBuffers(1, &m.vbo);
    glBindBuffer(GL_ARRAY_BUFFER, m.vbo);
    glBufferData(GL_ARRAY_BUFFER, nv * 32L, nullptr, GL_DYNAMIC_DRAW);
    glGenBuffers(1, &m.ibo);
    glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, m.ibo);
    glBufferData(GL_ELEMENT_ARRAY_BUFFER, ni * 4L, indices, GL_STATIC_DRAW);
    const int size[3] = {3, 3, 2}, off[3] = {0, 12, 24};
    for (int i = 0; i < 3; i++) {
        glEnableVertexAttribArray(i);
        glVertexAttribPointer(i, size[i], GL_FLOAT, GL_FALSE, 32, (void *)(long)off[i]);
    }
    glBindVertexArray(0);
    return mesh_count++;
}

void tamila_vp_update(int mesh, const float *v) {
    if (mesh < 0 || mesh >= mesh_count) return;
    glBindBuffer(GL_ARRAY_BUFFER, meshes[mesh].vbo);
    glBufferSubData(GL_ARRAY_BUFFER, 0, meshes[mesh].nv * 32L, v);
}

void tamila_vp_draw(const float *c, float radius, float *yaw, float *pitch, float *zoom) {
    init();
    ImVec2 size = ImGui::GetContentRegionAvail();
    if (size.x < 16 || size.y < 16) return;
    resize((int)size.x, (int)size.y);

    const float cy = cosf(*yaw), sy = sinf(*yaw), cp = cosf(*pitch), sp = sinf(*pitch);
    const float dist = radius * 3.4f * *zoom;
    // Base de cámara: derecha, arriba, atrás.
    const float r[3] = {cy, 0, -sy}, u[3] = {-sy * sp, cp, -cy * sp}, b[3] = {sy * cp, sp, cy * cp};
    float view[16] = {r[0], u[0], b[0], 0, r[1], u[1], b[1], 0, r[2], u[2], b[2], 0, 0, 0, -dist, 1};
    for (int i = 0; i < 3; i++) {
        view[12] -= r[i] * c[i];
        view[13] -= u[i] * c[i];
        view[14] -= b[i] * c[i];
    }
    const float f = 1.0f / tanf(0.35f), zn = dist * 0.02f, zf = dist * 8.0f;
    const float proj[16] = {f * size.y / size.x, 0, 0, 0, 0, f, 0, 0, 0, 0, (zf + zn) / (zn - zf), -1, 0, 0, 2 * zf * zn / (zn - zf), 0};
    float mvp[16];
    for (int col = 0; col < 4; col++)
        for (int row = 0; row < 4; row++) {
            float s = 0;
            for (int k = 0; k < 4; k++) s += proj[k * 4 + row] * view[col * 4 + k];
            mvp[col * 4 + row] = s;
        }

    glBindFramebuffer(GL_FRAMEBUFFER, fbo);
    glViewport(0, 0, fb_w, fb_h);
    glDisable(GL_SCISSOR_TEST);
    glDisable(GL_BLEND);
    glDisable(GL_CULL_FACE);
    glEnable(GL_DEPTH_TEST);
    glClearColor(0.055f, 0.07f, 0.11f, 1);
    glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    glUseProgram(prog);
    glUniformMatrix4fv(glGetUniformLocation(prog, "mvp"), 1, GL_FALSE, mvp);
    glUniform3f(glGetUniformLocation(prog, "light"), b[0], b[1], b[2]);
    glActiveTexture(GL_TEXTURE0);
    for (int i = 0; i < mesh_count; i++) {
        glBindTexture(GL_TEXTURE_2D, meshes[i].tex);
        glUniform4fv(glGetUniformLocation(prog, "color"), 1, meshes[i].color);
        glBindVertexArray(meshes[i].vao);
        glDrawElements(GL_TRIANGLES, meshes[i].ni, GL_UNSIGNED_INT, nullptr);
    }
    glBindVertexArray(0);
    glDisable(GL_DEPTH_TEST);
    glBindFramebuffer(GL_FRAMEBUFFER, 0);

    ImGui::Image((ImTextureID)(intptr_t)color_tex, size, ImVec2(0, 1), ImVec2(1, 0));
    if (ImGui::IsItemHovered()) {
        ImGuiIO &io = ImGui::GetIO();
        if (ImGui::IsMouseDown(0)) {
            *yaw -= io.MouseDelta.x * 0.01f;
            *pitch = fminf(1.4f, fmaxf(-1.4f, *pitch + io.MouseDelta.y * 0.01f));
        }
        *zoom = fminf(5.0f, fmaxf(0.2f, *zoom * (1.0f - io.MouseWheel * 0.1f)));
    }
}
}
