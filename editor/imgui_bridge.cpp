// imgui_bridge.cpp — implementación del puente C ABI.
// BIG O por frame:
//   frame_begin/end : O(1) + O(paneles visibles) para el layout de docks.
//   Widgets         : O(1) por widget (ImGui es append-only por frame).
//   Layout de docks : O(1) tras la primera construcción (DockBuilder cachea el nodo).
//   Eventos GLFW    : O(eventos pendientes) por frame.
// El docking (ImGuiDockBuilder) solo existe con IMGUI_ENABLE_DOCKING y vive en
// imgui_internal.h. La misma macro debe estar definida al compilar imgui.cpp
// (ver build.zig: flags -DIMGUI_ENABLE_DOCKING).
#ifndef IMGUI_ENABLE_DOCKING
#define IMGUI_ENABLE_DOCKING
#endif

#include <cstdio>
#include <cmath>
#include <vector>
static const float kRail = 72.0f;
#include "imgui_bridge.h"

#include "backends/imgui_impl_glfw.h"
#include "backends/imgui_impl_opengl3.h"
#include "imgui_internal.h"

#include <GLFW/glfw3.h>
#include <imgui.h>
#include <stdarg.h>
#include <string.h>

struct TamilaUi {
    const char *capture = nullptr;
    GLFWwindow *window = nullptr;
    int frame_count = 0;
    bool imgui_ready = false;
};

static void glfw_error_cb(int code, const char *desc) {
    (void)code;
    (void)desc;
}

extern "C" {

TamilaUi *tamila_ui_create(const char *title, int width, int height) {
    glfwSetErrorCallback(glfw_error_cb);
    if (!glfwInit()) {
        fprintf(stderr, "[tamila] glfwInit fallo\n");
        return nullptr;
    }
    glfwWindowHint(GLFW_CONTEXT_VERSION_MAJOR, 3);
    glfwWindowHint(GLFW_CONTEXT_VERSION_MINOR, 3);
    glfwWindowHint(GLFW_OPENGL_PROFILE, GLFW_OPENGL_CORE_PROFILE);
    glfwWindowHint(GLFW_OPENGL_FORWARD_COMPAT, GLFW_TRUE);

    auto *ui = new TamilaUi();
    ui->window = glfwCreateWindow(width, height, title, nullptr, nullptr);
    if (!ui->window) {
        delete ui;
        glfwTerminate();
        return nullptr;
    }
    glfwMakeContextCurrent(ui->window);
    glfwSwapInterval(1);

    IMGUI_CHECKVERSION();
    ImGui::CreateContext();
    ImGui::StyleColorsDark();
    ImGuiStyle &style = ImGui::GetStyle();
    style.WindowPadding = ImVec2(10.0f, 9.0f);
    style.FramePadding = ImVec2(8.0f, 5.0f);
    style.ItemSpacing = ImVec2(8.0f, 6.0f);
    style.WindowRounding = 6.0f;
    style.ChildRounding = 5.0f;
    style.FrameRounding = 4.0f;
    style.PopupRounding = 5.0f;
    style.ScrollbarRounding = 6.0f;
    style.GrabRounding = 4.0f;
    style.Colors[ImGuiCol_WindowBg] = ImVec4(0.055f, 0.067f, 0.090f, 1.0f);
    style.Colors[ImGuiCol_ChildBg] = ImVec4(0.045f, 0.055f, 0.075f, 1.0f);
    style.Colors[ImGuiCol_FrameBg] = ImVec4(0.105f, 0.125f, 0.165f, 1.0f);
    style.Colors[ImGuiCol_FrameBgHovered] = ImVec4(0.150f, 0.245f, 0.350f, 1.0f);
    style.Colors[ImGuiCol_Button] = ImVec4(0.115f, 0.180f, 0.255f, 1.0f);
    style.Colors[ImGuiCol_ButtonHovered] = ImVec4(0.160f, 0.330f, 0.485f, 1.0f);
    style.Colors[ImGuiCol_Header] = ImVec4(0.105f, 0.245f, 0.365f, 1.0f);
    style.Colors[ImGuiCol_HeaderHovered] = ImVec4(0.150f, 0.315f, 0.465f, 1.0f);
    style.Colors[ImGuiCol_Tab] = ImVec4(0.075f, 0.110f, 0.160f, 1.0f);
    style.Colors[ImGuiCol_TabActive] = ImVec4(0.105f, 0.250f, 0.370f, 1.0f);
    ImGui::GetIO().ConfigFlags |= ImGuiConfigFlags_DockingEnable | ImGuiConfigFlags_ViewportsEnable;
    // Sin persistencia en imgui.ini: el layout de docks lo construye el DockBuilder
    // al arrancar. Si se deja el ini, un layout guardado puede hacer que el builder
    // salta su fase de construcción y deje ventanas nuevas flotando.
    ImGui::GetIO().IniFilename = nullptr;

    ImGui_ImplGlfw_InitForOpenGL(ui->window, true);
    ImGui_ImplOpenGL3_Init("#version 150");
    ui->imgui_ready = true;
    return ui;
}

// O(1) + coste de.shutdown de ImGui/GLFW.
void tamila_ui_destroy(TamilaUi *ui) {
    if (!ui) return;
    if (ui->imgui_ready) {
        ImGui_ImplOpenGL3_Shutdown();
        ImGui_ImplGlfw_Shutdown();
        ImGui::DestroyContext();
    }
    if (ui->window) glfwDestroyWindow(ui->window);
    glfwTerminate();
    delete ui;
}

// O(1) + O(eventos pendientes) al bombear eventos.
bool tamila_ui_frame_begin(TamilaUi *ui) {
    glfwPollEvents();
    ImGui_ImplOpenGL3_NewFrame();
    ImGui_ImplGlfw_NewFrame();
    ImGui::NewFrame();
    ui->frame_count++;
    return true;
}

// O(1) + O(triángulos de la UI).
void tamila_ui_frame_end(TamilaUi *ui) {
    ImGui::Render();
    int fb_w = 0, fb_h = 0;
    glfwGetFramebufferSize(ui->window, &fb_w, &fb_h);
    glViewport(0, 0, fb_w, fb_h);
    glClearColor(0.027f, 0.035f, 0.059f, 1.0f);
    glClear(GL_COLOR_BUFFER_BIT);
    ImGui_ImplOpenGL3_RenderDrawData(ImGui::GetDrawData());
    if (ui->capture) {
        std::vector<unsigned char> px((size_t)fb_w * fb_h * 3);
        glPixelStorei(GL_PACK_ALIGNMENT, 1);
        glReadPixels(0, 0, fb_w, fb_h, GL_RGB, GL_UNSIGNED_BYTE, px.data());
        if (FILE *f = fopen(ui->capture, "wb")) {
            fprintf(f, "P6\n%d %d\n255\n", fb_w, fb_h);
            for (int y = fb_h - 1; y >= 0; y--) fwrite(&px[(size_t)y * fb_w * 3], 1, (size_t)fb_w * 3, f);
            fclose(f);
        }
        ui->capture = nullptr;
    }
    if (ImGui::GetIO().ConfigFlags & ImGuiConfigFlags_ViewportsEnable) {
        ImGui::UpdatePlatformWindows();
        ImGui::RenderPlatformWindowsDefault();
        glfwMakeContextCurrent(ui->window);
    }
    glfwSwapBuffers(ui->window);
}

// O(1).
bool tamila_ui_should_close(TamilaUi *ui) {
    return glfwWindowShouldClose(ui->window) != 0;
}

// O(eventos pendientes).
void tamila_ui_pump_events(TamilaUi *ui) {
    (void)ui;
    glfwPollEvents();
}

bool tamila_ui_code(char *buffer, int size, const int *marks, int mark_count) {
    int lines = 1;
    for (const char *p = buffer; *p; p++) lines += *p == '\n';
    ImGui::BeginChild("##code", ImVec2(0, 0), ImGuiChildFlags_Borders, ImGuiWindowFlags_HorizontalScrollbar);
    const float lh = ImGui::GetTextLineHeight(), pad = ImGui::GetStyle().FramePadding.y;
    const float height = fmaxf((lines + 2) * lh + 2 * pad, ImGui::GetContentRegionAvail().y);
    const ImVec2 origin = ImGui::GetCursorScreenPos();
    ImDrawList *draw = ImGui::GetWindowDrawList();
    const float gutter = 48.0f, top = ImGui::GetWindowPos().y, bottom = top + ImGui::GetWindowSize().y;
    for (int n = 0; n < lines; n++) {
        const float y = origin.y + pad + n * lh;
        if (y + lh < top || y > bottom) continue;
        bool bad = false;
        for (int m = 0; m < mark_count; m++) bad |= marks[m] == n;
        char num[16];
        snprintf(num, sizeof num, "%4d", n + 1);
        if (bad) draw->AddRectFilled(ImVec2(origin.x, y), ImVec2(origin.x + gutter - 4, y + lh), IM_COL32(150, 40, 50, 255));
        draw->AddText(ImVec2(origin.x + 4, y), bad ? IM_COL32_WHITE : IM_COL32(110, 125, 150, 255), num);
    }
    ImGui::SetCursorScreenPos(ImVec2(origin.x + gutter, origin.y));
    const bool changed = ImGui::InputTextMultiline("##src", buffer, (size_t)size, ImVec2(-1, height), ImGuiInputTextFlags_AllowTabInput);
    ImGui::EndChild();
    return changed;
}

void tamila_ui_cancel_close(TamilaUi *ui) { glfwSetWindowShouldClose(ui->window, GLFW_FALSE); }

int tamila_ui_unsaved_dialog(void) {
    int choice = 0;
    ImGui::OpenPopup("Cambios sin guardar");
    ImGui::SetNextWindowPos(ImGui::GetMainViewport()->GetCenter(), ImGuiCond_Appearing, ImVec2(0.5f, 0.5f));
    if (ImGui::BeginPopupModal("Cambios sin guardar", nullptr, ImGuiWindowFlags_AlwaysAutoResize)) {
        ImGui::TextUnformatted("El documento tiene cambios sin guardar.");
        if (ImGui::Button("Guardar y salir")) choice = 1;
        ImGui::SameLine();
        if (ImGui::Button("Salir sin guardar")) choice = 2;
        ImGui::SameLine();
        if (ImGui::Button("Cancelar") || ImGui::IsKeyPressed(ImGuiKey_Escape)) choice = 3;
        if (choice) ImGui::CloseCurrentPopup();
        ImGui::EndPopup();
    }
    return choice;
}

void tamila_ui_focus(const char *window) { ImGui::SetWindowFocus(window); }

void tamila_ui_capture(TamilaUi *ui, const char *path) { ui->capture = path; }

void tamila_ui_rail(TamilaUi *ui) {
    (void)ui;
    struct Item { const char *label, *window; };
    static const Item items[] = {{"3D", "Viewport"}, {"Shade", "ShaderForge · Editor de materiales"}, {"Anim", "Timeline"}, {"Audio", "Audio"},
                                 {"Code", "Code"}, {"Tools", "Tools"}, {"Video", nullptr}, {"MCP", nullptr}, {"VCS", nullptr}, {"Config", nullptr}};
    static int active = 0;
    ImGuiViewport *vp = ImGui::GetMainViewport();
    ImGui::SetNextWindowPos(vp->WorkPos);
    ImGui::SetNextWindowSize(ImVec2(kRail, vp->WorkSize.y));
    ImGui::SetNextWindowViewport(vp->ID);
    ImGui::Begin("##rail", nullptr, ImGuiWindowFlags_NoDecoration | ImGuiWindowFlags_NoDocking |
                                     ImGuiWindowFlags_NoMove | ImGuiWindowFlags_NoSavedSettings);
    for (int i = 0; i < 10; i++) {
        if (i == 7) ImGui::SetCursorPosY(vp->WorkSize.y - 3 * 46.0f - 8);
        const bool on = i == active;
        ImGui::BeginDisabled(!items[i].window);
        if (on) ImGui::PushStyleColor(ImGuiCol_Button, ImGui::GetStyleColorVec4(ImGuiCol_ButtonActive));
        if (ImGui::Button(items[i].label, ImVec2(-1, 40))) {
            active = i;
            ImGui::SetWindowFocus(items[i].window);
        }
        if (on) ImGui::PopStyleColor();
        ImGui::EndDisabled();
    }
    ImGui::End();
    // El Viewport es la vista inicial (las ventanas ya existen en el segundo frame).
    if (ImGui::GetFrameCount() == 3) ImGui::SetWindowFocus("Viewport");
}

// O(1) tras la primera construcción: DockBuilder cachea el nodo.
void tamila_ui_build_dock_layout(TamilaUi *ui) {
    (void)ui;
    ImGuiViewport *vp = ImGui::GetMainViewport();
    ImGui::SetNextWindowPos(ImVec2(vp->WorkPos.x + kRail, vp->WorkPos.y));
    ImGui::SetNextWindowSize(ImVec2(vp->WorkSize.x - kRail, vp->WorkSize.y));
    ImGui::SetNextWindowViewport(vp->ID);
    ImGui::Begin("##tamila_root", nullptr,
                 ImGuiWindowFlags_NoDocking | ImGuiWindowFlags_NoTitleBar |
                 ImGuiWindowFlags_NoCollapse | ImGuiWindowFlags_NoResize |
                 ImGuiWindowFlags_NoMove | ImGuiWindowFlags_NoBringToFrontOnFocus |
                 ImGuiWindowFlags_NoNavFocus | ImGuiWindowFlags_NoBackground);

    ImGuiID dockspace_id = ImGui::GetID("TamilaDockspace");
    if (!ImGui::DockBuilderGetNode(dockspace_id)) {
        ImGui::DockBuilderRemoveNode(dockspace_id);
        ImGui::DockBuilderAddNode(dockspace_id, ImGuiDockNodeFlags_DockSpace);
        ImGui::DockBuilderSetNodeSize(dockspace_id, vp->WorkSize);

        ImGuiID center = dockspace_id;
        ImGuiID left = ImGui::DockBuilderSplitNode(center, ImGuiDir_Left, 0.18f, nullptr, &center);
        ImGuiID right = ImGui::DockBuilderSplitNode(center, ImGuiDir_Right, 0.24f, nullptr, &center);
        ImGuiID bottom = ImGui::DockBuilderSplitNode(center, ImGuiDir_Down, 0.30f, nullptr, &center);
        // La statusbar es una franja fina: 0.18 del nodo inferior ≈ 48 px, que es
        // lo que necesitan la barra de pestañas y una línea de texto.
        ImGuiID status = ImGui::DockBuilderSplitNode(bottom, ImGuiDir_Down, 0.18f, nullptr, &bottom);
        ImGuiID top = ImGui::DockBuilderSplitNode(center, ImGuiDir_Up, 0.085f, nullptr, &center);

        // Barra superior: menubar + toolbar
        ImGui::DockBuilderDockWindow("Menubar", top);
        ImGui::DockBuilderDockWindow("Toolbar", top);

        // Panel izquierdo: jerarquía y assets
        ImGui::DockBuilderDockWindow("Outliner", left);
        ImGui::DockBuilderDockWindow("Assets", left);

        // Panel central: viewport, UV y grafo de shader
        ImGui::DockBuilderDockWindow("ShaderForge · Editor de materiales", center);
        ImGui::DockBuilderDockWindow("Viewport", center);
        ImGui::DockBuilderDockWindow("UV", center);
        ImGui::DockBuilderDockWindow("Code", center);

        // Panel derecho: inspectores
        ImGui::DockBuilderDockWindow("Inspector", right);
        ImGui::DockBuilderDockWindow("Transform", right);
        ImGui::DockBuilderDockWindow("Material", right);
        ImGui::DockBuilderDockWindow("Rig", right);

        // Panel inferior: timeline y herramientas
        ImGui::DockBuilderDockWindow("Timeline", bottom);
        ImGui::DockBuilderDockWindow("Curves", bottom);
        ImGui::DockBuilderDockWindow("Audio", bottom);
        ImGui::DockBuilderDockWindow("Console", bottom);
        ImGui::DockBuilderDockWindow("Profiler", bottom);
        ImGui::DockBuilderDockWindow("Tools", bottom);
        ImGui::DockBuilderDockWindow("Problems", bottom);
        ImGui::DockBuilderDockWindow("Build", bottom);

        // Barra de estado (zona 5 del mockup HTML)
        ImGui::DockBuilderDockWindow("Statusbar", status);

        ImGui::DockBuilderFinish(dockspace_id);
    }
    ImGui::DockSpace(dockspace_id);
    ImGui::End();
}

// O(1): una ventana ImGui por llamada.
bool tamila_ui_begin(TamilaUi *ui, const char *name, int flags) {
    if (ui && ui->frame_count == 1 &&
        strcmp(name, "ShaderForge · Editor de materiales") == 0) {
        ImGui::SetNextWindowFocus();
    }
    return ImGui::Begin(name, nullptr, (ImGuiWindowFlags)flags);
}

// O(1).
void tamila_ui_end(TamilaUi *ui) {
    (void)ui;
    ImGui::End();
}

// O(1): longitud de la cadena.
void tamila_ui_text(TamilaUi *ui, const char *s) {
    (void)ui;
    ImGui::TextUnformatted(s);
}

// O(1) + formato.
void tamila_ui_textf(TamilaUi *ui, const char *fmt, ...) {
    (void)ui;
    va_list args;
    va_start(args, fmt);
    ImGui::TextV(fmt, args);
    va_end(args);
}

// O(1).
void tamila_ui_text_int(TamilaUi *ui, const char *label, int value) {
    (void)ui;
    ImGui::Text("%s: %d", label, value);
}

// O(1).
bool tamila_ui_button(TamilaUi *ui, const char *label) {
    (void)ui;
    return ImGui::Button(label);
}

// O(1).
bool tamila_ui_checkbox(TamilaUi *ui, const char *label, int *value) {
    (void)ui;
    bool v = (*value != 0);
    const bool changed = ImGui::Checkbox(label, &v);
    *value = v ? 1 : 0;
    return changed;
}

// O(1): selección de un único nodo visible.
bool tamila_ui_selectable(TamilaUi *ui, const char *label, bool selected) {
    (void)ui;
    return ImGui::Selectable(label, selected);
}

// O(1): parámetro escalar acotado.
bool tamila_ui_slider_float(TamilaUi *ui, const char *label, float *value, float min_value, float max_value) {
    (void)ui;
    return ImGui::SliderFloat(label, value, min_value, max_value, "%.3f");
}

// O(longitud del texto): edición de un buffer del llamador, sin asignación dinámica.
bool tamila_ui_input_text(TamilaUi *ui, const char *label, char *buffer, int buffer_size) {
    (void)ui;
    return ImGui::InputText(label, buffer, static_cast<size_t>(buffer_size));
}

// O(1).
void tamila_ui_separator(TamilaUi *ui) {
    (void)ui;
    ImGui::Separator();
}

// O(1).
void tamila_ui_same_line(TamilaUi *ui) {
    (void)ui;
    ImGui::SameLine();
}

// O(1).
void tamila_ui_set_next_window_size(TamilaUi *ui, float w, float h) {
    (void)ui;
    ImGui::SetNextWindowSize(ImVec2(w, h));
}

// O(1).
void tamila_ui_set_next_window_pos(TamilaUi *ui, float x, float y) {
    (void)ui;
    ImGui::SetNextWindowPos(ImVec2(x, y));
}

// O(1).
int tamila_ui_get_frame_count(TamilaUi *ui) { return ui->frame_count; }

} // extern "C"
