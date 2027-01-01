# Investigacion: como se genera pelo en cine y en tiempo real

Fuentes comprobadas el 2026-12-31. Cada referencia esta atada a una decision
concreta del codigo, para que el documento sea util y no decorativo.

## 1. La unidad que se simula: la guia, no la hebra

**Yuksel et al., "Advanced Techniques in Real-time Hair Rendering and Simulation",
SIGGRAPH 2010 course notes.** En el capitulo de hair meshes define:

- **interpolacion de hebra simple**: hebras generadas alrededor de una curva
  modelada explicitamente;
- **interpolacion multihebra**: hebras generadas *entre* varias curvas,
  interpolando sus formas.

El motor de hebras es exactamente la segunda: cada hebra guarda dos guias y un
peso (guide0, guide1, weight0, 32 bytes en total). Por eso el coste de la
simulacion es O(guias), no O(hebras).

- Fuente: notas del curso, mirror de NVIDIA Developer:
  https://developer.download.nvidia.com/presentations/2010/SIGGRAPH/HairCourse_SIGGRAPH2010.pdf

## 2. Las hebras se dibujan, no se almacenan

**Bhokare, Montalvo, Diaz, Yuksel, "Real-Time Hair Rendering with Hair Meshes",
SIGGRAPH 2024.** La hebra se genera en el shader a partir de una malla de pelo
(mesh shaders), con reparto de trabajo entre vertex y texture units y un LOD por
niveles. Miden 100 personajes con 100.000 hebras rasterizadas en 2 ms en una
RTX 4090 con 8x MSAA.

De aqui sale el reparto del motor: la tabla canonica de 32 bytes por hebra es el
"groom", y la malla de cintas es el LOD que se dibuja.

- https://dl.acm.org/doi/fullHtml/10.1145/3641519.3657521

La estructura de la que nace el anterior es **Yuksel et al., "Hair Meshes", ACM
TOG 2009**.

## 3. El peinado se hace fuera; el motor solo simula y rasteriza

**Documentacion de Groom de Unreal Engine 5.9.** Unreal no peina: importa un
groom ya peinado (Alembic, con la convencion de nombres por grupo: pelo de
cabeza, vello, barba, pestanas, cejas) y ofrece LOD de **strands / cards / mesh**
mas fisica por Niagara.

En el pipeline de aqui el peinado lo hace el generador procedural de hebras y
el visor solo previsualiza el mismo resultado.

- https://dev.epicgames.com/documentation/unreal-engine/groom-components-and-assets-in-unreal-engine

Las herramientas de peinado que aparecen en esa lista (XGen, Ornatrix, Yeti,
Shave and a Haircut, Houdini) son las que fijan el estandar de la industria:
un groom exportado, no pelo a pelo.

## 4. La caida con inercia: VRMC_springBone

**Especificacion VRMC_springBone 1.0 (vrm-c).** Cadenas de articulaciones con
colisionadores esfera/capsula, inercia que vuelve a la orientacion original y
parametros de rigidez, desaceleracion y gravedad.

El export de hebras ya escribe una cadena de cuatro articulaciones por grupo
(VRMC_springBone.springs) y conserva VRMC_vrm cuando el origen es VRM 1.0. El
trabajo pendiente (hito M4) es que la dinamica del motor tenga la misma
inferencia: hoy la deformacion es una funcion estatica del tiempo, sin estado.

- https://github.com/vrm-c/vrm-specification/blob/master/specification/VRMC_springBone-1.0/README.md

## 5. El sombreado: tangente, no normal; melanina

El modelo de Kajiya-Kay (y el de Yuksel, "Physically-based hair shading")
sombrea la hebra por su **tangente**, porque el grosor proyectado de una hebra
es menor que un pixel. De ahi el KHR_materials_anisotropy que ya emite el export
y la tangente por vertice que el visor manda al shader.

La concentracion de melanina es lo que fija el color: eumelanina (negro a
castano) y feomelanina (pelirrojo a rubio). El codigo actual tiene el brown fijo
escrito a mano (strand_rgba); el hito M2 lo sustituye por el modelo de color
con raiz, punta, paletas y parametros fisicos.

## 6. Lo que NO se encontro

No hay una extension de material de pelo ratificada en Khronos que se pueda dar
por verificada, asi que los parametros fisicos del pelo viajan en la extension
propia del proyecto (SF_hair_groom), que el export ya escribe, y no en una
suposicion. La extension propia queda como el sitio donde anadir el pelo cuando
el modelado lo pida.

## 7. Decisiones del motor que salen de aqui

| Decision del codigo | De donde sale |
| --- | --- |
| La unidad simulada es la guia; O(G·C) por frame | interpolacion multihebra (SIGGRAPH 2010) |
| 32 bytes por hebra y el groom como canonico, la cinta como LOD | hair meshes (SIGGRAPH 2024) + Unreal |
| Tangente por vertice y anisotropia en el material | Kajiya-Kay / Yuksel |
| Cadenas de muelles por grupo en el GLB | VRMC_springBone 1.0 |
| El color sale de melanina, no de un RGB fijo | modelo de sombreado de pelo |
