// The panel card's glass, made as the app makes it (`glass.rs`): behind the
// card is the clip grid itself, at its real place, blurred very wide, under
// a light tint, so the card catches the light spilling over from the clips
// beside it, like a macOS sidebar.
//
// The clips' pictures are painted at 1/8 scale on transparent, blurred
// (three box passes per axis, close to a Gaussian), and only the light is
// saturated and laid over the card's own colour (saturating the card's
// slightly blue grey turned it visibly blue). The result is rounded to 8 bits
// once, with an ordered threshold, so the gradient has no bands. Made again
// only when the clips near the card or the layout change: scrolling only
// moves it (`Glass.tsx`).

/** The picture is made at this fraction of the grid's size. */
export const SCALE = 1 / 8
/** Blur radius in pixels. */
export const RADIUS = 150
/** The light is this much more saturated. */
export const SATURATE = 2.6
/** Clips this far into the grid (from its left edge) light the card. */
export const REACH = RADIUS * 1.5
/** How much of the grid the picture covers beyond what's on screen, above
 *  and below, in screens: scrolling that far needs no new picture. */
export const AHEAD = 2

/** A clip near the card: its picture's place in the grid (from the grid's
 *  left edge and the page's top) and the picture, once there is one. */
export type Tile = { x: number; y: number; w: number; h: number; picture: CanvasImageSource | null }

/** The part of the grid a glass picture covers, in the same terms. */
export type Area = { left: number; top: number; right: number; bottom: number }

/** One box blur pass of radius `r` along rows (`horizontal`) or columns,
 *  edges clamped. `buf`: `w`×`h` pixels, four floats each. */
export function boxBlur(buf: Float32Array, w: number, h: number, r: number, horizontal: boolean) {
  const n = horizontal ? w : h
  const lines = horizontal ? h : w
  const step = horizontal ? 4 : w * 4
  const tmp = new Float32Array(n * 4)
  const win = 2 * r + 1
  const at = (i: number) => (i < 0 ? 0 : i >= n ? n - 1 : i)
  for (let line = 0; line < lines; line++) {
    const base = horizontal ? line * w * 4 : line * 4
    let a0 = 0
    let a1 = 0
    let a2 = 0
    let a3 = 0
    for (let i = -r; i <= r; i++) {
      const o = base + at(i) * step
      a0 += buf[o]
      a1 += buf[o + 1]
      a2 += buf[o + 2]
      a3 += buf[o + 3]
    }
    for (let i = 0; i < n; i++) {
      tmp[i * 4] = a0 / win
      tmp[i * 4 + 1] = a1 / win
      tmp[i * 4 + 2] = a2 / win
      tmp[i * 4 + 3] = a3 / win
      const add = base + at(i + r + 1) * step
      const sub = base + at(i - r) * step
      a0 += buf[add] - buf[sub]
      a1 += buf[add + 1] - buf[sub + 1]
      a2 += buf[add + 2] - buf[sub + 2]
      a3 += buf[add + 3] - buf[sub + 3]
    }
    for (let i = 0; i < n; i++) {
      const o = base + i * step
      buf[o] = tmp[i * 4]
      buf[o + 1] = tmp[i * 4 + 1]
      buf[o + 2] = tmp[i * 4 + 2]
      buf[o + 3] = tmp[i * 4 + 3]
    }
  }
}

const lin = (v: number) => Math.pow(v / 255, 2.2)

/** Pixels (sRGB, how much each is covered in alpha) as light: linear,
 *  premultiplied, as floats. */
export function lightOf(px: Uint8ClampedArray): Float32Array {
  const out = new Float32Array(px.length)
  for (let i = 0; i < px.length; i += 4) {
    const a = px[i + 3] / 255
    if (a === 0) continue
    out[i] = lin(px[i]) * a
    out[i + 1] = lin(px[i + 1]) * a
    out[i + 2] = lin(px[i + 2]) * a
    out[i + 3] = a
  }
  return out
}

/** The blurred light as the card's picture: only the light saturated, over
 *  the card's colour (`card`, 0–255 sRGB), as strongly as the app has it in
 *  each palette, rounded to 8 bits with an ordered threshold. Opaque. */
export function compose(buf: Float32Array, w: number, h: number, card: [number, number, number], dark: boolean): Uint8ClampedArray<ArrayBuffer> {
  const out = new Uint8ClampedArray(w * h * 4)
  const base = card.map(lin)
  const strength = dark ? 0.9 : 0.55
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4
      const a = buf[i + 3]
      const [cr, cg, cb] = a > 1e-4 ? [buf[i] / a, buf[i + 1] / a, buf[i + 2] / a] : [0, 0, 0]
      const l = 0.2126 * cr + 0.7152 * cg + 0.0722 * cb
      const sat = (c: number) => Math.max(0, l + (c - l) * SATURATE)
      const k = a * strength
      const mixed = [base[0] * (1 - k) + sat(cr) * k, base[1] * (1 - k) + sat(cg) * k, base[2] * (1 - k) + sat(cb) * k]
      const frac = (v: number) => v - Math.floor(v)
      const n = frac(52.982918 * frac(0.06711056 * x + 0.00583715 * y)) - 0.5
      for (let c = 0; c < 3; c++) {
        const v = Math.min(1, Math.max(0, mixed[c]))
        out[i + c] = Math.round(Math.pow(v, 1 / 2.2) * 255 + n)
      }
      out[i + 3] = 255
    }
  }
  return out
}

/** Make the glass picture for `area` in `canvas` (resized to it, 1/8 of the
 *  area's size): the tiles painted at their places, blurred, laid over the
 *  card's colour. */
export function drawGlass(canvas: HTMLCanvasElement, tiles: Tile[], area: Area, card: [number, number, number], dark: boolean) {
  const w = Math.max(2, Math.ceil((area.right - area.left) * SCALE))
  const h = Math.max(2, Math.ceil((area.bottom - area.top) * SCALE))
  canvas.width = w
  canvas.height = h
  const g = canvas.getContext('2d', { willReadFrequently: true })
  if (!g) return
  g.clearRect(0, 0, w, h)
  g.imageSmoothingEnabled = true
  g.imageSmoothingQuality = 'high'
  for (const t of tiles) {
    if (!t.picture) continue
    const x0 = Math.floor((t.x - area.left) * SCALE)
    const y0 = Math.floor((t.y - area.top) * SCALE)
    g.drawImage(t.picture, x0, y0, Math.max(1, Math.round(t.w * SCALE)), Math.max(1, Math.round(t.h * SCALE)))
  }
  const light = lightOf(g.getImageData(0, 0, w, h).data)
  // Three box passes per axis: σ = radius / 2.
  const r = Math.max(1, Math.round((RADIUS * SCALE) / 2))
  for (let pass = 0; pass < 3; pass++) {
    boxBlur(light, w, h, r, true)
    boxBlur(light, w, h, r, false)
  }
  g.putImageData(new ImageData(compose(light, w, h, card, dark), w, h), 0, 0)
}
