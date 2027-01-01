import * as THREE from "three";

import {
  deformGuides,
  emptyRibbons,
  generate,
  guideLines,
  writeRibbons,
  type Deform,
  type Shape,
} from "./lib/hebras/engine.ts";
import { scalp } from "./lib/hebras/scalpAsset.ts";

const MAX_RIBBONS = 6000;
const SEGMENTS = 7;

export type Motion = {
  bend: number;
  wind: number;
  windFreq: number;
  stiffness: number;
  groupLock: number;
};

export type Mask = { under: boolean; awn: boolean; fly: boolean };

export type StageHandle = {
  setBake: (shape: Shape, mask: Mask) => void;
  setMotion: (motion: Motion) => void;
  setGuides: (visible: boolean) => void;
  dispose: () => void;
};

const HAIR_VERT = /* glsl */ `
attribute vec3 root;
attribute float env;
attribute float phaseGuide;
attribute float phaseClump;
attribute vec3 color;
attribute vec4 fiber;
uniform float uTime;
uniform float uBend;
uniform float uWind;
uniform float uFreq;
uniform float uStiff;
uniform float uLock;
uniform vec3 uCam;
varying vec3 vCol;
varying vec3 vT;
varying float vAcross;
varying vec3 vWorld;
void main() {
  float phase = mix(phaseGuide, phaseClump, uLock);
  float tt = uTime * uFreq;
  float signal = sin(tt * 6.2831853 + phase * 6.2831853) * 0.75
    + sin(tt * 2.13 * 6.2831853 + phase * 3.1) * 0.25;
  float amount = (uBend + uWind * signal) * (1.0 - uStiff);
  vec3 wind = normalize(vec3(1.0, 0.04, 0.14));
  vec3 rel = position - root;
  float len = length(rel);
  vec3 dir = len > 1e-5 ? rel / len : vec3(0.0, 1.0, 0.0);
  vec3 bent = normalize(dir + wind * amount * env);
  vec3 pos = root + bent * len;
  vec3 fiberN = normalize(fiber.xyz + wind * amount * env);
  vec3 world = (modelMatrix * vec4(pos, 1.0)).xyz;
  vec3 T = normalize(mat3(modelMatrix) * fiberN);
  vec3 Vdir = normalize(uCam - world);
  vec3 sideRaw = cross(T, Vdir);
  float sl = length(sideRaw);
  vec3 side = sl > 1e-4 ? sideRaw / sl : vec3(1.0, 0.0, 0.0);
  world += side * uv.y * fiber.w;
  vWorld = world;
  vT = T;
  vCol = color;
  vAcross = uv.y;
  gl_Position = projectionMatrix * viewMatrix * vec4(world, 1.0);
}
`;

const HAIR_FRAG = /* glsl */ `
precision highp float;
varying vec3 vCol;
varying vec3 vT;
varying float vAcross;
varying vec3 vWorld;
uniform vec3 uLight;
uniform vec3 uCam;
void main() {
  float across = abs(vAcross);
  if (across > 0.92) discard;
  vec3 T = normalize(vT);
  vec3 L = normalize(uLight);
  vec3 V = normalize(uCam - vWorld);
  float tdL = clamp(dot(T, L), -1.0, 1.0);
  float tdV = clamp(dot(T, V), -1.0, 1.0);
  float primary = pow(max(0.0, tdL * tdV + sqrt(max(0.0, (1.0 - tdL * tdL) * (1.0 - tdV * tdV)))), 46.0);
  float shifted = tdL + 0.18;
  float secondary = pow(max(0.0, shifted * tdV + sqrt(max(0.0, (1.0 - shifted * shifted) * (1.0 - tdV * tdV)))), 10.0);
  float wrap = pow(sqrt(max(0.0, 1.0 - tdL * tdL)), 0.8);
  vec3 col = vCol * (0.22 + 0.78 * wrap);
  col += vec3(1.0, 0.9, 0.76) * primary * 0.5;
  col += vCol * secondary * 0.42;
  gl_FragColor = vec4(col, 1.0);
}
`;

export function mount(
  canvas: HTMLCanvasElement,
  hooks?: { onReady?: () => void },
): StageHandle {
  const renderer = new THREE.WebGLRenderer({
    canvas,
    antialias: true,
    alpha: false,
    powerPreference: "high-performance",
  });
  renderer.setPixelRatio(Math.min(2, window.devicePixelRatio || 1));
  renderer.setClearColor(0x100e0c, 1);
  renderer.outputColorSpace = THREE.SRGBColorSpace;

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(30, 1, 0.05, 40);
  const target = new THREE.Vector3(0, -0.28, 0);
  let theta = 0.55;
  let phi = 1.22;
  let dist = 4.7;
  let dragging = false;
  let idle = 0;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  const key = new THREE.DirectionalLight(0xfff1df, 2.6);
  key.position.set(1.6, 2.4, 2.2);
  scene.add(key);
  const fill = new THREE.DirectionalLight(0xc9d2dc, 0.55);
  fill.position.set(-2.2, 1.4, -1.2);
  scene.add(fill);
  scene.add(new THREE.AmbientLight(0x6a5c52, 0.55));

  const floor = new THREE.Mesh(
    new THREE.CircleGeometry(2.4, 48),
    new THREE.MeshStandardMaterial({ color: 0x161310, roughness: 1, metalness: 0 }),
  );
  floor.rotation.x = -Math.PI / 2;
  floor.position.y = -1.12;
  scene.add(floor);

  const scalpMat = new THREE.MeshStandardMaterial({
    color: 0x5c4a42,
    roughness: 0.76,
    metalness: 0,
  });
  const head = new THREE.Mesh(new THREE.SphereGeometry(1, 72, 56), scalpMat);
  head.scale.set(0.86, 1.03, 0.82);
  scene.add(head);

  const hairMat = new THREE.ShaderMaterial({
    vertexShader: HAIR_VERT,
    fragmentShader: HAIR_FRAG,
    uniforms: {
      uTime: { value: 0 },
      uBend: { value: 0.16 },
      uWind: { value: 0.28 },
      uFreq: { value: 0.32 },
      uStiff: { value: 0.2 },
      uLock: { value: 0.86 },
      uLight: { value: new THREE.Vector3(1.6, 2.4, 2.2).normalize() },
      uCam: { value: new THREE.Vector3() },
    },
    side: THREE.DoubleSide,
  });

  const buffers = emptyRibbons(MAX_RIBBONS, SEGMENTS);
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(buffers.positions, 3));
  geo.setAttribute("normal", new THREE.BufferAttribute(buffers.normals, 3));
  geo.setAttribute("color", new THREE.BufferAttribute(buffers.colors, 3));
  geo.setAttribute("fiber", new THREE.BufferAttribute(buffers.tangents, 4));
  geo.setAttribute("uv", new THREE.BufferAttribute(buffers.uvs, 2));
  geo.setAttribute("root", new THREE.BufferAttribute(buffers.roots, 3));
  geo.setAttribute("env", new THREE.BufferAttribute(buffers.env, 1));
  geo.setAttribute("phaseGuide", new THREE.BufferAttribute(buffers.phaseGuide, 1));
  geo.setAttribute("phaseClump", new THREE.BufferAttribute(buffers.phaseClump, 1));
  geo.setIndex(new THREE.BufferAttribute(buffers.indices, 1));
  geo.setDrawRange(0, 0);
  const hair = new THREE.Mesh(geo, hairMat);
  hair.frustumCulled = false;
  scene.add(hair);

  const guideGeo = new THREE.BufferGeometry();
  const guideMat = new THREE.LineBasicMaterial({ color: 0xc6a36a, transparent: true, opacity: 0.7 });
  const guideLinesMesh = new THREE.LineSegments(guideGeo, guideMat);
  guideLinesMesh.visible = false;
  guideLinesMesh.frustumCulled = false;
  scene.add(guideLinesMesh);

  let groom = generate({ ...defaultBakeShape(), strands: 1 }, scalp);
  let showGuides = false;
  let motion: Motion = { bend: 0.16, wind: 0.28, windFreq: 0.32, stiffness: 0.2, groupLock: 0.86 };
  let bakeTimer = 0;
  let pending: { shape: Shape; mask: Mask } | null = null;
  let readySent = false;
  let disposed = false;

  function resize() {
    const w = canvas.clientWidth || 1;
    const h = canvas.clientHeight || 1;
    camera.aspect = w / Math.max(1, h);
    camera.updateProjectionMatrix();
    renderer.setSize(w, h, false);
  }

  function applyCamera() {
    const sinP = Math.sin(phi);
    camera.position.set(
      target.x + dist * sinP * Math.sin(theta),
      target.y + dist * Math.cos(phi),
      target.z + dist * sinP * Math.cos(theta),
    );
    camera.lookAt(target);
    (hairMat.uniforms.uCam.value as THREE.Vector3).copy(camera.position);
  }

  function markAttribs() {
    for (const name of [
      "position",
      "normal",
      "color",
      "fiber",
      "uv",
      "root",
      "env",
      "phaseGuide",
      "phaseClump",
    ]) {
      geo.getAttribute(name).needsUpdate = true;
    }
    geo.getIndex()!.needsUpdate = true;
  }

  function rebuild(shape: Shape, mask: Mask) {
    const strands = Math.max(400, Math.min(MAX_RIBBONS, Math.round(shape.strands)));
    groom = generate({ ...shape, strands }, scalp);
    const rest: Deform = {
      bend: 0,
      wind: 0,
      windFreq: motion.windFreq,
      time: 0,
      stiffness: 1,
      groupLock: 1,
    };
    deformGuides(groom, rest);
    const written = writeRibbons(groom, buffers, mask);
    markAttribs();
    geo.setDrawRange(0, written * (SEGMENTS - 1) * 6);
    refreshGuides(0);
    if (!readySent) {
      readySent = true;
      hooks?.onReady?.();
    }
  }

  function refreshGuides(time: number) {
    if (!showGuides) return;
    deformGuides(groom, {
      bend: motion.bend,
      wind: motion.wind,
      windFreq: motion.windFreq,
      time,
      stiffness: motion.stiffness,
      groupLock: motion.groupLock,
    });
    const lines = guideLines(groom);
    guideGeo.setAttribute("position", new THREE.BufferAttribute(lines, 3));
  }

  function applyUniforms(time: number) {
    hairMat.uniforms.uTime.value = time;
    hairMat.uniforms.uBend.value = motion.bend;
    hairMat.uniforms.uWind.value = motion.wind;
    hairMat.uniforms.uFreq.value = motion.windFreq;
    hairMat.uniforms.uStiff.value = motion.stiffness;
    hairMat.uniforms.uLock.value = motion.groupLock;
  }

  let time = 0;
  let last = performance.now();
  function frame(now: number) {
    if (disposed) return;
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    if (!reduced && !dragging) {
      idle += dt;
      if (idle > 1.4) theta += dt * 0.12;
      time += dt;
    }
    if (pending && now >= bakeTimer) {
      const job = pending;
      pending = null;
      rebuild(job.shape, job.mask);
    }
    applyUniforms(time);
    if (showGuides) refreshGuides(time);
    applyCamera();
    renderer.render(scene, camera);
    requestAnimationFrame(frame);
  }

  function onDown(e: PointerEvent) {
    dragging = true;
    idle = 0;
    canvas.setPointerCapture(e.pointerId);
    canvas.dataset.lx = String(e.clientX);
    canvas.dataset.ly = String(e.clientY);
  }
  function onMove(e: PointerEvent) {
    if (!dragging) return;
    const lx = Number(canvas.dataset.lx || e.clientX);
    const ly = Number(canvas.dataset.ly || e.clientY);
    theta -= (e.clientX - lx) * 0.007;
    phi = Math.min(1.7, Math.max(0.45, phi - (e.clientY - ly) * 0.006));
    canvas.dataset.lx = String(e.clientX);
    canvas.dataset.ly = String(e.clientY);
  }
  function onUp() {
    dragging = false;
    idle = 0;
  }
  function onWheel(e: WheelEvent) {
    e.preventDefault();
    dist = Math.min(6.2, Math.max(1.7, dist * Math.exp(e.deltaY * 0.001)));
  }

  canvas.addEventListener("pointerdown", onDown);
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerup", onUp);
  canvas.addEventListener("pointercancel", onUp);
  canvas.addEventListener("wheel", onWheel, { passive: false });
  const ro = new ResizeObserver(resize);
  ro.observe(canvas);
  resize();
  applyCamera();
  requestAnimationFrame(frame);

  return {
    setBake(shape, mask) {
      pending = { shape, mask };
      bakeTimer = performance.now() + (readySent ? 70 : 0);
    },
    setMotion(next) {
      motion = next;
    },
    setGuides(visible) {
      showGuides = visible;
      guideLinesMesh.visible = visible;
    },
    dispose() {
      disposed = true;
      ro.disconnect();
      canvas.removeEventListener("pointerdown", onDown);
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerup", onUp);
      canvas.removeEventListener("pointercancel", onUp);
      canvas.removeEventListener("wheel", onWheel);
      geo.dispose();
      hairMat.dispose();
      scalpMat.dispose();
      head.geometry.dispose();
      guideGeo.dispose();
      guideMat.dispose();
      renderer.dispose();
    },
  };
}

function defaultBakeShape(): Shape {
  return {
    seed: 7,
    guides: 96,
    clumps: 12,
    strands: 2800,
    length: 0.62,
    gravity: 0.42,
    fluff: 0.86,
    clumpTight: 0.5,
    spread: 0.78,
    curl: 0.28,
  };
}
