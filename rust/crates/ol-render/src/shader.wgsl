// o.x = layer opacity (applied to premultiplied texture samples).
struct U { m: mat4x4<f32>, o: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;

struct VIn { @location(0) pos: vec2<f32>, @location(1) a: vec4<f32> };
struct VOut { @builtin(position) p: vec4<f32>, @location(0) a: vec4<f32> };

@vertex fn vs(i: VIn) -> VOut {
  var o: VOut;
  o.p = u.m * vec4<f32>(i.pos, 0.0, 1.0);
  o.a = i.a;
  return o;
}

// Vector: a = premultiplied color. Tile: a.xy = uv.
@fragment fn fs_color(i: VOut) -> @location(0) vec4<f32> { return i.a; }

@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@fragment fn fs_tex(i: VOut) -> @location(0) vec4<f32> {
  return textureSample(tex, samp, i.a.xy) * u.o.x;
}
