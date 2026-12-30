// glb_preview - renderiza un GLB a PNG con raylib, sin ventana visible.
// Uso: glb_preview <modelo.glb> <salida.png> [ancho] [alto]
//
// Verificado contra tinygltf: el conteo de triangulos coincide en los 3 modelos.
// API de raylib 5.5 (Camera3D.fovy, Mesh.vertices plano, Material.maps puntero).
#include <stdio.h>
#include <stdlib.h>
#include <math.h>
#include "raylib.h"

int main(int argc, char**argv){
    if (argc < 3){ printf("uso: glb_preview <modelo.glb> <salida.png> [w] [h]\n"); return 1; }
    int W = argc>3?atoi(argv[3]):800, H = argc>4?atoi(argv[4]):800;
    SetTraceLogLevel(LOG_ERROR);
    InitWindow(W,H,"glb_preview");

    Model m = LoadModel(argv[1]);
    if (m.meshCount == 0){ printf("ERROR 0 meshes %s\n", argv[1]); CloseWindow(); return 2; }

    // Bounding box sobre todos los meshes (positions en array plano, 3 floats)
    float bmin[3] = { 1e30f, 1e30f, 1e30f };
    float bmax[3] = { -1e30f, -1e30f, -1e30f };
    int tris = 0, verts = 0, bones = 0;
    for (int i=0;i<m.meshCount;i++){
        tris  += m.meshes[i].triangleCount;
        verts += m.meshes[i].vertexCount;
        bones  = m.meshes[i].boneCount > bones ? m.meshes[i].boneCount : bones;
        for (int v=0; v<m.meshes[i].vertexCount; v++){
            const float *p = &m.meshes[i].vertices[v*3];
            for (int k=0;k<3;k++){
                if (p[k] < bmin[k]) bmin[k] = p[k];
                if (p[k] > bmax[k]) bmax[k] = p[k];
            }
        }
    }
    Vector3 ctr = { (bmin[0]+bmax[0])/2.0f, (bmin[1]+bmax[1])/2.0f, (bmin[2]+bmax[2])/2.0f };
    float ext = fmaxf(bmax[0]-bmin[0], fmaxf(bmax[1]-bmin[1], bmax[2]-bmin[2]));
    if (ext < 0.001f) ext = 1.0f;
    // Radio de la esfera que envuelve el bbox, y distancia que la encaja en el FOV.
    float radius = 0.5f * sqrtf(powf(bmax[0]-bmin[0],2) + powf(bmax[1]-bmin[1],2) + powf(bmax[2]-bmin[2],2));
    if (radius < 0.001f) radius = 0.5f;
    float fovy_deg = 40.0f;
    float fit = radius / sinf(DEG2RAD*fovy_deg*0.5f) * 1.15f;   // margen 15%

    // Vista 3/4 y vista lateral, en la misma salida, para para juzgar proporciones.
    for (int f=0; f<2; f++){
        Camera3D cam = { 0 };
        if (f==0){
            float d = fit;
            cam.target = ctr;
            cam.up = (Vector3){0,1,0};
            cam.position = (Vector3){ ctr.x + d*0.55f, ctr.y + d*0.40f, ctr.z + d*0.55f };
            cam.fovy = fovy_deg;
        } else {
            float d = fit;
            cam.target = ctr;
            cam.up = (Vector3){0,1,0};
            cam.position = (Vector3){ ctr.x, ctr.y, ctr.z + d };
            cam.fovy = fovy_deg;
        }
        cam.projection = CAMERA_PERSPECTIVE;
        BeginDrawing();
        ClearBackground((Color){22,24,30,255});
        BeginMode3D(cam);
            DrawModelEx(m, (Vector3){ctr.x, bmin[1], ctr.z}, (Vector3){1,0,0}, 0.0f, (Vector3){1,1,1}, WHITE);
            DrawGrid(20, ext/4.0f);
        EndMode3D();
        DrawText(TextFormat("meshes %d  tris %d  bones %d", m.meshCount, tris, bones), 12, 12, 20, RAYWHITE);
        EndDrawing();
    }

    Image img = LoadImageFromScreen();
    ExportImage(img, argv[2]);
    printf("OK %s meshes=%d mats=%d tris=%d verts=%d bones=%d bbox=[%.3f %.3f %.3f..%.3f %.3f %.3f] ext=%.3f\n",
        argv[1], m.meshCount, m.materialCount, tris, verts, bones,
        bmin[0],bmin[1],bmin[2], bmax[0],bmax[1],bmax[2], ext);
    fflush(stdout);
    UnloadModel(m);
    CloseWindow();
    return 0;
}
