import { canvasColorSpace } from "./tiles";

/**
 * A look applied on the GPU, after the viewer's canvas is drawn: each screen pixel goes through
 * the look's 3D table (baked in Rust by `looks::bake_lut`), then strength, the gamut fit and
 * the display curve, the same math as `TilePixel::finish` in Rust. Moving the strength slider
 * only changes a uniform; another look or recipe only swaps the table.
 *
 * `src-tauri/src/lut.rs` holds the same interpolation for the ΔE2000 test, and `checkGpu`
 * compares this GPU's output with the CPU's at run time.
 */

export type GpuLut = {
  /** f32 RGB, `size`³ nodes, red fastest; values are linear BT.709 with the sRGB curve. */
  data: Float32Array;
  size: number;
  /** What the table was baked for: changes when the table does. */
  key: string;
};

export type GpuGrade = { lut: GpuLut; strength: number };

const VERTEX = `#version 300 es
void main() {
  // One triangle that covers the screen.
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
precision highp sampler3D;
uniform sampler2D src;
uniform sampler3D lut;
uniform int n;
uniform float strength;
uniform bool p3;
uniform bool dither;
out vec4 color;

// Rows of the matrices in Rust (looks.rs); GLSL's mat3 takes columns, so v * M is M_rust · v.
const mat3 P3_TO_709 = mat3(1.2249401, -0.2249404, 0.0, -0.042056955, 1.0420571, 0.0, -0.019637555, -0.07863605, 1.0982735);
const mat3 BT709_TO_P3 = mat3(0.8224621, 0.177538, 0.0, 0.0331942, 0.9668058, 0.0, 0.01708267, 0.0723974, 0.9105199);
const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

vec3 decode(vec3 v) {
  vec3 a = abs(v);
  vec3 d = mix(pow((a + 0.055) / 1.055, vec3(2.4)), a / 12.92, lessThanEqual(a, vec3(0.04045)));
  return sign(v) * d;
}
vec3 encode(vec3 v) {
  vec3 a = abs(v);
  vec3 e = mix(1.055 * pow(a, vec3(1.0 / 2.4)) - 0.055, a * 12.92, lessThanEqual(a, vec3(0.0031308)));
  return sign(v) * e;
}

vec3 at(ivec3 i) { return texelFetch(lut, i, 0).rgb; }

// Tetrahedral interpolation, as lut::sample.
vec3 sampleLut(vec3 c) {
  vec3 x = clamp(c, 0.0, 1.0) * float(n - 1);
  ivec3 i = min(ivec3(floor(x)), ivec3(n - 2));
  vec3 f = x - vec3(i);
  vec3 c000 = at(i);
  vec3 c111 = at(i + ivec3(1));
  if (f.r >= f.g) {
    if (f.g >= f.b) return (1.0 - f.r) * c000 + (f.r - f.g) * at(i + ivec3(1, 0, 0)) + (f.g - f.b) * at(i + ivec3(1, 1, 0)) + f.b * c111;
    if (f.r >= f.b) return (1.0 - f.r) * c000 + (f.r - f.b) * at(i + ivec3(1, 0, 0)) + (f.b - f.g) * at(i + ivec3(1, 0, 1)) + f.g * c111;
    return (1.0 - f.b) * c000 + (f.b - f.r) * at(i + ivec3(0, 0, 1)) + (f.r - f.g) * at(i + ivec3(1, 0, 1)) + f.g * c111;
  }
  if (f.b >= f.g) return (1.0 - f.b) * c000 + (f.b - f.g) * at(i + ivec3(0, 0, 1)) + (f.g - f.r) * at(i + ivec3(0, 1, 1)) + f.r * c111;
  if (f.b >= f.r) return (1.0 - f.g) * c000 + (f.g - f.b) * at(i + ivec3(0, 1, 0)) + (f.b - f.r) * at(i + ivec3(0, 1, 1)) + f.r * c111;
  return (1.0 - f.g) * c000 + (f.g - f.r) * at(i + ivec3(0, 1, 0)) + (f.r - f.b) * at(i + ivec3(1, 1, 0)) + f.b * c111;
}

// A pixel's own triangular noise in [-1, 1], as looks::dither (not the same pattern).
float hash(uint v) {
  v ^= v >> 16; v *= 0x7feb352du; v ^= v >> 15; v *= 0x846ca68bu; v ^= v >> 16;
  return float(v) / 4294967295.0;
}
float noise(uvec2 p, uint c) {
  uint seed = (p.x * 0x9e3779b9u) ^ (p.y * 0x85ebca6bu) ^ (c * 0xc2b2ae35u);
  return hash(seed) + hash(seed ^ 0x68e31da4u) - 1.0;
}

void main() {
  ivec2 size = textureSize(src, 0);
  ivec2 p = ivec2(gl_FragCoord.xy);
  vec4 t = texelFetch(src, ivec2(p.x, size.y - 1 - p.y), 0);
  if (t.a == 0.0) { color = vec4(0.0); return; }
  vec3 src709 = decode(t.rgb);
  if (p3) src709 = src709 * P3_TO_709;
  vec3 graded = decode(sampleLut(t.rgb));
  vec3 o = src709 + (graded - src709) * strength;
  float gray = clamp(dot(o, LUMA), 0.0, 1.0);
  if (p3) o = o * BT709_TO_P3;
  float lo = min(o.r, min(o.g, o.b));
  float hi = max(o.r, max(o.g, o.b));
  float k = 1.0;
  if (lo < 0.0 && gray > lo) k = min(k, gray / (gray - lo));
  if (hi > 1.0 && hi > gray) k = min(k, (1.0 - gray) / (hi - gray));
  if (k < 1.0) o = gray + (o - gray) * max(k, 0.0);
  vec3 e = encode(o);
  if (dither) {
    uvec2 q = uvec2(p);
    e += 0.5 / 255.0 * vec3(noise(q, 0u), noise(q, 1u), noise(q, 2u));
  }
  e = clamp(e, 0.0, 1.0);
  color = vec4(e * t.a, t.a);
}`;

function compile(gl: WebGL2RenderingContext, type: number, source: string) {
  const shader = gl.createShader(type)!;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader) ?? "shader");
  return shader;
}

export class GpuLook {
  private gl: WebGL2RenderingContext;
  private program: WebGLProgram;
  private source: WebGLTexture;
  private table: WebGLTexture;
  private tableKey: string | null = null;
  private uniforms: Record<"src" | "lut" | "n" | "strength" | "p3" | "dither", WebGLUniformLocation | null>;
  private hasSource = false;
  readonly p3 = canvasColorSpace === "display-p3";

  /** Throws when WebGL2 isn't there or the shader doesn't build. */
  constructor(readonly canvas: HTMLCanvasElement | OffscreenCanvas) {
    const gl = canvas.getContext("webgl2", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false, stencil: false, preserveDrawingBuffer: false }) as WebGL2RenderingContext | null;
    if (!gl) throw new Error("WebGL2 isn't available");
    this.gl = gl;
    // Pixels go through untouched: the 2D canvas and this one share a color space.
    if ("drawingBufferColorSpace" in gl) gl.drawingBufferColorSpace = canvasColorSpace;
    if ("unpackColorSpace" in gl) (gl as WebGL2RenderingContext & { unpackColorSpace: PredefinedColorSpace }).unpackColorSpace = canvasColorSpace;
    const program = gl.createProgram()!;
    gl.attachShader(program, compile(gl, gl.VERTEX_SHADER, VERTEX));
    gl.attachShader(program, compile(gl, gl.FRAGMENT_SHADER, FRAGMENT));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? "program");
    this.program = program;
    const u = (name: string) => gl.getUniformLocation(program, name);
    this.uniforms = { src: u("src"), lut: u("lut"), n: u("n"), strength: u("strength"), p3: u("p3"), dither: u("dither") };
    this.source = gl.createTexture()!;
    this.table = gl.createTexture()!;
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    for (const [t, target] of [
      [this.source, gl.TEXTURE_2D],
      [this.table, gl.TEXTURE_3D],
    ] as const) {
      gl.bindTexture(target, t);
      gl.texParameteri(target, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
      gl.texParameteri(target, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.texParameteri(target, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(target, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    }
  }

  /** Let the browser have the context back. */
  dispose() {
    this.gl.getExtension("WEBGL_lose_context")?.loseContext();
  }

  get lost() {
    return this.gl.isContextLost();
  }

  /** The pixels to grade: the 2D canvas as drawn, or a test image. */
  setSource(source: TexImageSource) {
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.source);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, source);
    this.hasSource = true;
  }

  private setTable(lut: GpuLut) {
    if (this.tableKey === lut.key) return;
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_3D, this.table);
    gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGB32F, lut.size, lut.size, lut.size, 0, gl.RGB, gl.FLOAT, lut.data);
    this.tableKey = lut.key;
  }

  /** Draw the source through `grade`, filling this canvas. */
  render(grade: GpuGrade, dither = true) {
    if (!this.hasSource) return;
    const gl = this.gl;
    this.setTable(grade.lut);
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.useProgram(this.program);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.source);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_3D, this.table);
    gl.uniform1i(this.uniforms.src, 0);
    gl.uniform1i(this.uniforms.lut, 1);
    gl.uniform1i(this.uniforms.n, grade.lut.size);
    gl.uniform1f(this.uniforms.strength, Math.min(1, Math.max(0, grade.strength)));
    gl.uniform1i(this.uniforms.p3, this.p3 ? 1 : 0);
    gl.uniform1i(this.uniforms.dither, dither ? 1 : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /** The rendered pixels, RGBA top row first (for the run-time check). */
  read(width: number, height: number): Uint8Array {
    const gl = this.gl;
    const out = new Uint8Array(width * height * 4);
    gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, out);
    // GL's rows run bottom-up.
    const row = width * 4;
    const flipped = new Uint8Array(out.length);
    for (let y = 0; y < height; y++) flipped.set(out.subarray((height - 1 - y) * row, (height - y) * row), y * row);
    return flipped;
  }
}

/** Whether this webview can grade on the GPU at all (checked once). */
export const gpuAvailable: boolean = (() => {
  try {
    new GpuLook(document.createElement("canvas")).dispose();
    return true;
  } catch {
    return false;
  }
})();
