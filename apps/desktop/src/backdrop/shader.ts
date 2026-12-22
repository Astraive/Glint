// The backdrop's one shader (WebGL 2): eight abstract chrome sculptures, one
// per manager area, drawn from distance functions and lit by an invented
// studio. No texture, model or image file is involved. Colours arrive as
// uniforms read from brand.css, so the palette stays in one place.

export const VERTEX_SHADER = `#version 300 es
void main() {
  // One triangle that covers the window.
  vec2 corner = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}`;

/** Number of colour stops in the metal ramp, dark to bright. */
export const RAMP_STOPS = 7;

export const FRAGMENT_SHADER = `#version 300 es
precision highp float;
precision highp int;

uniform vec2 u_center;   // sculpture centre, in pixels from the bottom left
uniform float u_radius;  // sculpture radius, in pixels
uniform float u_time;
uniform vec2 u_tilt;     // pointer, -1..1
uniform int u_from;
uniform int u_to;
uniform float u_mix;
uniform float u_gap;     // how far Home's sphere or Installed's stack has come apart
uniform float u_light;   // 1 = light scheme
uniform float u_strength;
uniform vec3 u_ramp[${RAMP_STOPS}];

out vec4 color;

mat2 turn(float a) { float c = cos(a), s = sin(a); return mat2(c, -s, s, c); }

float join(float a, float b, float k) {
  float h = max(k - abs(a - b), 0.0) / k;
  return min(a, b) - h * h * k * 0.25;
}

float carve(float a, float b, float k) { return -join(-a, -b, k); }

float ring(vec3 p, float radius, float tube) {
  return length(vec2(length(p.xz) - radius, p.y)) - tube;
}

float slab(vec3 p, float radius) {
  p.y += 0.12 * dot(p.xz, p.xz);
  vec2 d = vec2(length(p.xz) - radius, abs(p.y) - 0.13) + 0.125;
  return (min(max(d.x, d.y), 0.0) + length(max(d, 0.0)) - 0.125) * 0.9;
}

float sculpture(int id, vec3 p) {
  if (id == 0) { // Home: a sphere cut along Glint's diagonal
    p.xz *= turn(0.35);
    p.xy *= turn(-0.7854);
    float side = p.y < 0.0 ? -1.0 : 1.0;
    vec3 q = p - vec3(side * u_gap * 0.8, side * u_gap * 0.45, 0.0);
    float half_space = 0.02 + u_gap * 0.45 - abs(p.y) + 0.045 * dot(p.xz, p.xz) * smoothstep(0.0, 0.1, u_gap);
    return carve(length(q) - 0.98, half_space, 0.1) * 0.85;
  }
  if (id == 1) { // Discover: drops finding each other
    float w = u_time * 0.35;
    float d = length(p - vec3(-0.38, 0.12, 0.0)) - 0.46;
    d = join(d, length(p - vec3(0.32 + 0.04 * sin(w), 0.36, -0.12)) - 0.27, 0.22);
    d = join(d, length(p - vec3(0.5, -0.3 + 0.05 * cos(w * 1.3), 0.1)) - 0.36, 0.22);
    d = join(d, length(p - vec3(-0.12, -0.62 - 0.05 * sin(w * 0.8), -0.1)) - 0.2, 0.22);
    d = join(d, length(p - vec3(0.02, 0.86 + 0.05 * cos(w), 0.1)) - 0.13, 0.22);
    return join(d, length(p - vec3(0.98, 0.18 + 0.06 * sin(w * 1.1), 0.0)) - 0.12, 0.22);
  }
  if (id == 2) { // Installed: a settled stack that lifts apart to take in another piece
    p.xy *= turn(-0.22);
    p.yz *= turn(0.62);
    float d = slab(p - vec3(-0.12 * u_gap, -0.52 - 0.7 * u_gap, 0.0), 0.98);
    d = min(d, slab(p - vec3(0.1 + 0.3 * u_gap, -0.04, 0.0), 0.78));
    return min(d, slab(p - vec3(-0.06 - 0.3 * u_gap, 0.4 + 0.9 * u_gap, 0.0), 0.56));
  }
  if (id == 3) { // Customize: a bar being twisted into shape
    p.xy *= turn(0.5);
    p.xz *= turn(-1.9 * p.y - 0.6 - 0.25 * sin(u_time * 0.3));
    vec3 q = abs(p) - vec3(0.46, 1.12, 0.2) + 0.09;
    return (length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0) - 0.09) * 0.6;
  }
  if (id == 4) { // Preview: a frame with something in it
    p.yz *= turn(0.22);
    p.xz *= turn(-0.6);
    vec2 w = abs(p.xy) - vec2(0.98, 0.72) + 0.34;
    float edge = length(max(w, 0.0)) + min(max(w.x, w.y), 0.0) - 0.34;
    float d = length(vec2(edge, p.z)) - 0.1;
    return join(d, length(p - vec3(0.3 + 0.1 * sin(u_time * 0.3), -0.2, 0.0)) - 0.4, 0.08);
  }
  if (id == 5) { // Integrations: two links
    p.xy *= turn(0.5);
    vec3 a = p + vec3(0.36, 0.0, 0.0);
    vec3 b = p - vec3(0.36, 0.0, 0.0);
    a.yz *= turn(1.25);
    b.yz *= turn(-0.25);
    return join(ring(a, 0.56, 0.16), ring(b, 0.56, 0.16), 0.04);
  }
  if (id == 6) { // Developer: a lattice
    p.yz *= turn(0.5);
    p.xz *= turn(-0.5);
    vec3 q = p * 5.2;
    float g = abs(dot(sin(q), cos(q.yzx))) / 5.2 - 0.055;
    return carve(g, length(p) - 0.98, 0.08) * 0.6;
  }
  // Settings: nested dials
  vec3 a = p, b = p, c = p;
  float w = 0.15 * sin(u_time * 0.25);
  a.yz *= turn(0.5 + w);
  b.xy *= turn(1.1); b.yz *= turn(1.0 - w);
  c.xy *= turn(-0.9); c.yz *= turn(1.5 + w);
  float d = min(ring(a, 1.04, 0.06), ring(b, 0.78, 0.06));
  return min(min(d, ring(c, 0.52, 0.06)), length(p) - 0.2);
}

float scene(vec3 p) {
  p.xz *= turn(0.16 * sin(u_time * 0.21) - 0.22 * u_tilt.x);
  p.yz *= turn(0.1 * sin(u_time * 0.17) - 0.16 * u_tilt.y);
  float d = sculpture(u_from, p);
  if (u_mix > 0.0) {
    // Mid-way the two shapes flow through a drop.
    float melt = 4.0 * u_mix * (1.0 - u_mix);
    d = mix(mix(d, sculpture(u_to, p), u_mix), length(p) - 0.7, 0.45 * melt) * 0.8;
  }
  return d;
}

vec3 metal(float v) {
  const float stops[${RAMP_STOPS}] = float[${RAMP_STOPS}](0.0, 0.22, 0.36, 0.55, 0.72, 0.86, 1.0);
  vec3 c = u_ramp[0];
  for (int i = 1; i < ${RAMP_STOPS}; i++) c = mix(c, u_ramp[i], clamp((v - stops[i - 1]) / (stops[i] - stops[i - 1]), 0.0, 1.0));
  return c;
}

// The studio the metal reflects: a bent softbox above, a floor below, a side
// strip and one hard light that leans towards the pointer.
float studio(vec3 r, vec3 light) {
  float w = r.y + 0.18 * sin(2.3 * r.x + 1.1 * r.z + 0.4 * sin(u_time * 0.2)) + 0.05 * sin(6.0 * r.x - 3.0 * r.z);
  float e = 0.07 + 0.95 * smoothstep(0.12, 0.3, w) * (1.0 - smoothstep(0.62, 0.92, w));
  e += 0.34 * (1.0 - smoothstep(-0.75, -0.08, w)) * (0.4 + 0.6 * smoothstep(-1.0, -0.8, w));
  e += 0.5 * smoothstep(0.55, 0.75, r.x) * smoothstep(-0.5, 0.1, r.y) * (1.0 - smoothstep(0.1, 0.2, w));
  float l = max(dot(r, light), 0.0);
  return e + 1.4 * pow(l, 90.0) + 0.35 * pow(l, 12.0);
}

float noise(vec2 p) { return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715)))); }

void main() {
  vec2 uv = (gl_FragCoord.xy - u_center) / u_radius;
  float px = 1.0 / u_radius;

  // Empty studio: a soft pool of light and Glint's diagonal blade behind.
  float pool = exp(-dot(uv + vec2(0.2, -0.1), uv + vec2(0.2, -0.1)) * 0.55);
  float across = (uv.x - uv.y) * 0.7071;
  float along = (uv.x + uv.y) * 0.7071;
  float blade = exp(-across * across * 900.0) + 0.22 * exp(-across * across * 14.0);
  blade *= exp(-along * along * 0.5);
  float value = mix(0.035 + 0.17 * pool + 0.42 * blade * u_strength, 0.925 + 0.05 * pool + 0.08 * blade * u_strength, u_light);

  if (dot(uv, uv) < 3.2 && u_strength > 0.0) {
    vec3 origin = vec3(0.0, 0.0, -5.0);
    vec3 dir = normalize(vec3(uv, 5.0));
    float t = 3.3;
    float nearest = 9.0;
    float at = t;
    bool hit = false;
    for (int i = 0; i < 84; i++) {
      float d = scene(origin + dir * t);
      if (d < nearest) { nearest = d; at = t; }
      if (d < px * 0.5) { hit = true; break; }
      t += d;
      if (t > 6.8) break;
    }
    float cover = hit ? 1.0 : 1.0 - smoothstep(0.0, px * 1.6, nearest);
    if (cover > 0.0) {
      vec3 p = origin + dir * at;
      vec3 n = vec3(0.0);
      for (int i = 0; i < 4; i++) {
        vec3 k = 0.5773 * (2.0 * vec3(((i + 3) >> 1) & 1, (i >> 1) & 1, i & 1) - 1.0);
        n += k * scene(p + k * 0.003);
      }
      n = normalize(n);
      float shade = 0.0;
      for (int i = 1; i <= 3; i++) shade += (0.09 * float(i) - scene(p + n * 0.09 * float(i))) / float(1 << i);
      shade = clamp(1.0 - 1.6 * shade, 0.15, 1.0);
      float graze = pow(1.0 - clamp(-dot(dir, n), 0.0, 1.0), 3.0);
      vec3 light = normalize(vec3(-0.55 + 0.5 * u_tilt.x, 0.75 + 0.35 * u_tilt.y, -0.5));
      float e = studio(reflect(dir, n), light);
      float dark = mix(e, 0.3, 0.75 * graze) * (0.55 + 0.45 * shade) * shade;
      float bright = (0.12 + 0.95 * pow(mix(e, 0.3, 0.75 * graze), 0.8)) * (0.6 + 0.4 * shade);
      // The lower left, where the words stand, falls into shadow.
      float lit = 0.2 + 0.8 * smoothstep(-0.95, -0.1, along);
      value = mix(value, mix(dark, bright, u_light), cover * lit * u_strength);
    }
  }
  // In a small window the words cross the sculpture. On dark, silver text needs
  // it to stay below this; dark text on the light scheme is safe as it is.
  value = min(value, mix(0.42, 1.0, max(smoothstep(0.5, 1.0, u_strength), u_light)));
  value += (noise(gl_FragCoord.xy) - 0.5) / 160.0;
  color = vec4(metal(clamp(value, 0.0, 1.0)), 1.0);
}`;
