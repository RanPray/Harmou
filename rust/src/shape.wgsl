// Every shape of the UI is one instanced quad: fills, glyphs, shadows, and the liquid parts.
struct Globals { size: vec2<f32>, srgb: f32, _pad: f32 };
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct Inst {
  @location(0) rect: vec4<f32>,    // x, y, w, h in pixels
  @location(1) data: vec4<f32>,    // glyph: atlas u0, v0, u1, v1; others: see `fs`
  @location(2) color: vec4<f32>,   // straight alpha
  @location(3) color2: vec4<f32>,
  @location(4) params: vec4<f32>,  // radius, kind, softness, phase
};

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) local: vec2<f32>,
  @location(1) half_size: vec2<f32>,
  @location(2) uv: vec2<f32>,
  @location(3) @interpolate(flat) data: vec4<f32>,
  @location(4) @interpolate(flat) color: vec4<f32>,
  @location(5) @interpolate(flat) color2: vec4<f32>,
  @location(6) @interpolate(flat) params: vec4<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, i: Inst) -> VOut {
  var corners = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
  let c = corners[vi];
  var pad = 0.0;
  if (i.params.y == 3.0) { pad = i.params.z * 2.0; }
  let p = i.rect.xy - vec2(pad) + c * (i.rect.zw + vec2(2.0 * pad));
  var o: VOut;
  o.pos = vec4(p.x / g.size.x * 2.0 - 1.0, 1.0 - p.y / g.size.y * 2.0, 0.0, 1.0);
  o.half_size = i.rect.zw * 0.5;
  o.local = p - (i.rect.xy + o.half_size);
  o.uv = mix(i.data.xy, i.data.zw, c);
  o.data = i.data;
  o.color = i.color;
  o.color2 = i.color2;
  o.params = i.params;
  return o;
}

// Corners whose curvature grows gradually, as ColorOS draws them. A full pill keeps its true half circles.
fn squircle(p: vec2<f32>, b: vec2<f32>, radius: f32) -> f32 {
  let most = min(b.x, b.y);
  var r = min(radius, most);
  var n = 2.0;
  if (r < most - 0.5) { n = 2.7; r = min(r * 1.22, most); }
  let q = abs(p) - b + vec2(r);
  let m = max(q, vec2(0.0)) / max(r, 0.001);
  return pow(pow(m.x, n) + pow(m.y, n), 1.0 / n) * r + min(max(q.x, q.y), 0.0) - r;
}

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
  let h = max(k - abs(a - b), 0.0) / max(k, 0.001);
  return min(a, b) - h * h * k * 0.25;
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
  let kind = v.params.y;
  let box = squircle(v.local, v.half_size, v.params.x);
  let inside = clamp(0.5 - box, 0.0, 1.0);
  var c = v.color;
  if (kind == 1.0) {
    // Glyph or icon.
    c.a *= textureSampleLevel(atlas, samp, v.uv, 0.0).r;
  } else if (kind == 2.0) {
    // Vertical gradient.
    c = mix(v.color, v.color2, clamp(v.local.y / (2.0 * v.half_size.y) + 0.5, 0.0, 1.0));
    c.a *= inside;
  } else if (kind == 3.0) {
    // Soft shadow.
    c.a *= 1.0 - smoothstep(-v.params.z, v.params.z, box);
  } else if (kind == 4.0) {
    // Liquid: data = level 0..1, wave height, wave length; two waves, the far one in color2.
    let x = v.local.x / v.data.z * 6.2832;
    let t = v.params.w;
    let top = v.half_size.y - v.data.x * 2.0 * v.half_size.y;
    let near_edge = top + v.data.y * (sin(x + t) + 0.45 * sin(x * 1.9 - t * 1.4));
    let far_edge = top + v.data.y * (sin(x * 0.8 - t * 0.9 + 2.0) + 0.5 * sin(x * 1.6 + t * 1.1)) - v.data.y * 0.9;
    let near_in = clamp(v.local.y - near_edge + 0.5, 0.0, 1.0);
    let far_in = clamp(v.local.y - far_edge + 0.5, 0.0, 1.0);
    let a = near_in + far_in * v.color2.a * (1.0 - near_in);
    c = vec4(mix(v.color2.rgb, v.color.rgb, near_in / max(a, 0.001)), v.color.a * a * inside);
  } else if (kind == 5.0) {
    // Two drops that melt together: data = x and radius of each, from the left edge.
    let px = v.local + v.half_size;
    let w = v.params.x;
    let a = squircle(vec2(px.x - v.data.x, v.local.y), vec2(w * v.data.y / max(v.half_size.y, 1.0) + v.data.y, v.data.y), v.data.y);
    let b = squircle(vec2(px.x - v.data.z, v.local.y), vec2(w * v.data.w / max(v.half_size.y, 1.0) + v.data.w, v.data.w), v.data.w);
    c.a *= clamp(0.5 - smooth_min(a, b, v.params.z), 0.0, 1.0);
  } else if (kind == 6.0) {
    // Light under the finger: data = its place from the top left, and how far it reaches.
    let d = distance(v.local + v.half_size, v.data.xy) / v.data.z;
    c.a *= inside * pow(1.0 - clamp(d, 0.0, 1.0), 2.0);
  } else if (kind == 7.0) {
    // Ring: softness is its width, phase how much of it is drawn, clockwise from the top.
    let turn = fract(atan2(v.local.x, -v.local.y) / 6.2832);
    c.a *= inside * clamp(0.5 + box + v.params.z, 0.0, 1.0);
    if (turn > v.params.w) { c.a *= 0.22; }
  } else {
    c.a *= inside;
  }
  var rgb = c.rgb;
  if (g.srgb > 0.5) { rgb = pow(rgb, vec3(2.2)); }
  return vec4(rgb * c.a, c.a);
}
