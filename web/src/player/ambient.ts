// The stage's light, as the app makes it on the GPU (`gpu_frames.rs`,
// GLOW_*): each new frame shrunk to 64×36 in linear light (each cell the
// average of 3×3 looks across the part it covers), blurred wide (a Gaussian,
// σ 6 cells: a soft wash, not shapes) and eased into the light so far (a
// fifth of the way each frame, so a cut fades over about a tenth of a second
// instead of flashing; afresh after a pause or a jump), then drawn big,
// sampled smoothly (a B-spline: plain bilinear shows a grid of diamonds this
// enlarged), a little more colourful, and kept dark behind the picture.
//
// WebGL 2, from the very frame the video shows (`requestVideoFrameCallback`
// says when there's a new one): it can't fall behind or go out of step, and
// a frame costs the GPU next to nothing. Rounded to the screen's 8 bits once,
// with an ordered threshold, so the dark gradient has no bands.

const W = 64
const H = 36

const VERTEX = `#version 300 es
in vec2 p;
out vec2 uv;
void main() {
  uv = p * 0.5 + 0.5;
  gl_Position = vec4(p, 0.0, 1.0);
}`

const SHRINK = `#version 300 es
precision highp float;
uniform sampler2D frame;
in vec2 uv;
out vec4 o;
vec3 lin(vec3 c) {
  c = clamp(c, 0.0, 1.0);
  return mix(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, step(c, vec3(0.04045)));
}
void main() {
  vec2 dims = vec2(textureSize(frame, 0));
  vec2 cell = vec2(1.0 / ${W}.0, 1.0 / ${H}.0);
  vec2 corner = floor(uv / cell) * cell;
  vec3 sum = vec3(0.0);
  for (int j = 0; j < 3; j++) {
    for (int i = 0; i < 3; i++) {
      vec2 q = corner + (vec2(float(i), float(j)) + 0.5) / 3.0 * cell;
      sum += lin(texelFetch(frame, ivec2(clamp(q * dims, vec2(0.0), dims - 1.0)), 0).rgb);
    }
  }
  o = vec4(sum / 9.0, 1.0);
}`

const BLUR = `#version 300 es
precision highp float;
uniform sampler2D small;
uniform sampler2D previous;
uniform float ease;
in vec2 uv;
out vec4 o;
void main() {
  vec2 texel = 1.0 / vec2(textureSize(small, 0));
  vec4 sum = vec4(0.0);
  float total = 0.0;
  // Every other cell (the sampler blends the one between), out to 12.
  for (int j = -6; j <= 6; j++) {
    for (int i = -6; i <= 6; i++) {
      vec2 d = vec2(float(i), float(j)) * 2.0;
      float w = exp(-dot(d, d) / (2.0 * 6.0 * 6.0));
      sum += texture(small, uv + texel * (d + 0.5)) * w;
      total += w;
    }
  }
  o = mix(texture(previous, uv), sum / total, ease);
}`

const SHOW = `#version 300 es
precision highp float;
uniform sampler2D light;
uniform vec3 stage;
uniform float dark;
in vec2 uv;
out vec4 o;
vec3 srgb(vec3 c) {
  c = clamp(c, 0.0, 1.0);
  return mix(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, c * 12.92, step(c, vec3(0.0031308)));
}
vec4 smoothly(vec2 q) {
  vec2 size = vec2(textureSize(light, 0));
  vec2 p = q * size - 0.5;
  vec2 f = fract(p);
  vec2 b = floor(p);
  vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
  vec2 w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
  vec2 w2 = (1.0 + 3.0 * f + 3.0 * f * f - 3.0 * f * f * f) / 6.0;
  vec2 w3 = f * f * f / 6.0;
  vec2 g0 = w0 + w1;
  vec2 g1 = w2 + w3;
  vec2 h0 = (b - 0.5 + w1 / g0) / size;
  vec2 h1 = (b + 1.5 + w3 / g1) / size;
  vec4 s00 = texture(light, vec2(h0.x, h0.y));
  vec4 s10 = texture(light, vec2(h1.x, h0.y));
  vec4 s01 = texture(light, vec2(h0.x, h1.y));
  vec4 s11 = texture(light, vec2(h1.x, h1.y));
  float gx = g1.x / (g0.x + g1.x);
  return mix(mix(s00, s10, gx), mix(s01, s11, gx), g1.y / (g0.y + g1.y));
}
void main() {
  // The frame's top row is the light's first: the screen counts from the bottom.
  vec3 c = smoothly(vec2(uv.x, 1.0 - uv.y)).rgb;
  // A little more colour: spread this wide it greys out.
  float grey = dot(c, vec3(0.2126, 0.7152, 0.0722));
  c = max(mix(vec3(grey), c, 1.35), vec3(0.0)) * 0.8;
  // Kept dark, so it sits behind the picture (the stage's colour over it).
  vec3 s = mix(srgb(c), stage, dark);
  float n = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
  o = vec4(s + n / 255.0, 1.0);
}`

/** A source the light is made from: the video, or a picture (the clip's
 *  thumbnail, before the video has a frame). */
export type LightSource = HTMLVideoElement | HTMLImageElement

export class Ambient {
  private gl: WebGL2RenderingContext
  private shrink: WebGLProgram
  private blur: WebGLProgram
  private show: WebGLProgram
  private frame: WebGLTexture
  private frameSize = [0, 0]
  private small: { tex: WebGLTexture; fb: WebGLFramebuffer }
  private light: { tex: WebGLTexture; fb: WebGLFramebuffer }[]
  private flip = 0
  private last = -Infinity
  private has = false

  /** Null where WebGL 2 isn't to be had. */
  static on(canvas: HTMLCanvasElement): Ambient | null {
    const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, premultipliedAlpha: false, powerPreference: 'low-power' })
    if (!gl) return null
    try {
      return new Ambient(gl)
    } catch {
      return null
    }
  }

  private constructor(gl: WebGL2RenderingContext) {
    this.gl = gl
    // Light as half floats where it can be drawn into (the gradient stays
    // smooth in the dark), else bytes.
    const floats = !!gl.getExtension('EXT_color_buffer_float') || !!gl.getExtension('EXT_color_buffer_half_float')
    const program = (fs: string) => {
      const p = gl.createProgram()
      for (const [type, src] of [
        [gl.VERTEX_SHADER, VERTEX],
        [gl.FRAGMENT_SHADER, fs],
      ] as const) {
        const s = gl.createShader(type)
        if (!s) throw new Error('no shader')
        gl.shaderSource(s, src)
        gl.compileShader(s)
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? 'shader')
        gl.attachShader(p, s)
      }
      gl.bindAttribLocation(p, 0, 'p')
      gl.linkProgram(p)
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? 'program')
      return p
    }
    this.shrink = program(SHRINK)
    this.blur = program(BLUR)
    this.show = program(SHOW)
    // One triangle over the whole target.
    const buf = gl.createBuffer()
    gl.bindBuffer(gl.ARRAY_BUFFER, buf)
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW)
    gl.enableVertexAttribArray(0)
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0)
    const texture = (filter: number) => {
      const t = gl.createTexture()
      gl.bindTexture(gl.TEXTURE_2D, t)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
      return t
    }
    const target = () => {
      const tex = texture(gl.LINEAR)
      if (floats) gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, W, H, 0, gl.RGBA, gl.HALF_FLOAT, null)
      else gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, W, H, 0, gl.RGBA, gl.UNSIGNED_BYTE, null)
      const fb = gl.createFramebuffer()
      gl.bindFramebuffer(gl.FRAMEBUFFER, fb)
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0)
      if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('framebuffer')
      return { tex, fb }
    }
    this.frame = texture(gl.NEAREST)
    this.small = target()
    this.light = [target(), target()]
    gl.bindFramebuffer(gl.FRAMEBUFFER, null)
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false)
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false)
  }

  /** Take in a new frame from `source` (`fresh`: start the light afresh from
   *  it, no fade from what was). Not drawn until [`draw`]. */
  take(source: LightSource, fresh = false) {
    const gl = this.gl
    const w = source instanceof HTMLVideoElement ? source.videoWidth : source.naturalWidth
    const h = source instanceof HTMLVideoElement ? source.videoHeight : source.naturalHeight
    if (!w || !h) return
    gl.bindTexture(gl.TEXTURE_2D, this.frame)
    if (this.frameSize[0] !== w || this.frameSize[1] !== h) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source)
      this.frameSize = [w, h]
    } else {
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, source)
    }
    gl.viewport(0, 0, W, H)
    // Shrunk to a few dozen cells.
    gl.useProgram(this.shrink)
    gl.uniform1i(gl.getUniformLocation(this.shrink, 'frame'), 0)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.frame)
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.small.fb)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    // Blurred, and the light so far a step towards it. Not taken in for a
    // moment (paused, a jump, a new clip): this frame alone.
    const now = performance.now()
    const ease = fresh || !this.has || now - this.last > 250 ? 1 : 0.2
    this.last = now
    this.has = true
    const from = this.light[this.flip]
    const to = this.light[1 - this.flip]
    gl.useProgram(this.blur)
    gl.uniform1i(gl.getUniformLocation(this.blur, 'small'), 0)
    gl.uniform1i(gl.getUniformLocation(this.blur, 'previous'), 1)
    gl.uniform1f(gl.getUniformLocation(this.blur, 'ease'), ease)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.small.tex)
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, from.tex)
    gl.bindFramebuffer(gl.FRAMEBUFFER, to.fb)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    gl.activeTexture(gl.TEXTURE0)
    this.flip = 1 - this.flip
  }

  /** Whether it has taken in a frame yet (there's light to draw). */
  get ready() {
    return this.has
  }

  /** Draw the light over the canvas, kept dark with the stage's colour
   *  (`stage`, 0–255) over it, as much as the palette has it. */
  draw(stage: [number, number, number], darkPalette: boolean) {
    if (!this.has) return
    const gl = this.gl
    const canvas = gl.canvas as HTMLCanvasElement
    gl.bindFramebuffer(gl.FRAMEBUFFER, null)
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.useProgram(this.show)
    gl.uniform1i(gl.getUniformLocation(this.show, 'light'), 0)
    gl.uniform3f(gl.getUniformLocation(this.show, 'stage'), stage[0] / 255, stage[1] / 255, stage[2] / 255)
    gl.uniform1f(gl.getUniformLocation(this.show, 'dark'), darkPalette ? 0.82 : 0.7)
    gl.activeTexture(gl.TEXTURE0)
    gl.bindTexture(gl.TEXTURE_2D, this.light[this.flip].tex)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }

  /** Let go of what it holds on the GPU. */
  dispose() {
    this.gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}
