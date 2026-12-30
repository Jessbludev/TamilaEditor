const float EXA_PI = 3.14159265359;

float exaHash31(vec3 p) {
  p = fract(p * 0.3183099 + vec3(0.1, 0.2, 0.3));
  p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

float exaNoise(vec3 p) {
  vec3 i = floor(p);
  vec3 f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  float n000 = exaHash31(i + vec3(0.0, 0.0, 0.0));
  float n100 = exaHash31(i + vec3(1.0, 0.0, 0.0));
  float n010 = exaHash31(i + vec3(0.0, 1.0, 0.0));
  float n110 = exaHash31(i + vec3(1.0, 1.0, 0.0));
  float n001 = exaHash31(i + vec3(0.0, 0.0, 1.0));
  float n101 = exaHash31(i + vec3(1.0, 0.0, 1.0));
  float n011 = exaHash31(i + vec3(0.0, 1.0, 1.0));
  float n111 = exaHash31(i + vec3(1.0, 1.0, 1.0));
  float x00 = mix(n000, n100, f.x);
  float x10 = mix(n010, n110, f.x);
  float x01 = mix(n001, n101, f.x);
  float x11 = mix(n011, n111, f.x);
  return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}

float exaGGXD(float NoH, float roughness) {
  float a = roughness * roughness;
  float a2 = a * a;
  float d = NoH * NoH * (a2 - 1.0) + 1.0;
  return a2 / (EXA_PI * d * d);
}

float exaSmithG(float NoV, float NoL, float roughness) {
  float r = roughness + 1.0;
  float k = (r * r) / 8.0;
  float gv = NoV / (NoV * (1.0 - k) + k);
  float gl = NoL / (NoL * (1.0 - k) + k);
  return gv * gl;
}

float exaFresnel(float NoV, float F0) {
  float m = 1.0 - NoV;
  float m2 = m * m;
  float m4 = m2 * m2;
  return F0 + (1.0 - F0) * m4 * m;
}

float exaCookTorrance(float NoV, float NoL, float NoH, float roughness, float F0) {
  float D = exaGGXD(NoH, roughness);
  float G = exaSmithG(NoV, NoL, roughness);
  float F = exaFresnel(NoV, F0);
  return D * G * F / (4.0 * NoV * NoL + 1e-4);
}
