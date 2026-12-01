// A clip's waveform as the app sends it up (`waveform::wave_bytes`): format
// 1, then three bytes a point: the lowest and the highest peak on the app's
// height scale (signed; 126 is the top, 127 where it clips), then the
// loudness (0 to 255). No points: the clip has no sound.

export type Points = { lo: Float32Array; hi: Float32Array; rms: Float32Array; clipped: Uint8Array }
export type Wave = Points | 'silent'

/** Heights (0 to 1) from the bytes, or `null` if they aren't a waveform. */
export function parseWave(buf: ArrayBuffer): Wave | null {
  const b = new Uint8Array(buf)
  if (b[0] !== 1 || (b.length - 1) % 3 !== 0) return null
  const n = (b.length - 1) / 3
  if (n === 0) return 'silent'
  const height = (byte: number) => {
    const v = Math.abs(byte > 127 ? byte - 256 : byte)
    return v >= 127 ? 1 : v / 126
  }
  const w: Points = { lo: new Float32Array(n), hi: new Float32Array(n), rms: new Float32Array(n), clipped: new Uint8Array(n) }
  for (let i = 0; i < n; i++) {
    const [l, h, r] = [b[1 + i * 3], b[2 + i * 3], b[3 + i * 3]]
    w.lo[i] = height(l)
    w.hi[i] = height(h)
    w.rms[i] = r / 255
    // -127 (as a byte, 129) or 127: it clips there.
    w.clipped[i] = l === 129 || h === 127 ? 1 : 0
  }
  return w
}

/** The heights for `cols` columns across the lane: the points under each
 *  column summarised (the lowest, the highest, the loudest), or read
 *  between points where columns are finer than points. */
export function columns(w: Points, cols: number): Points {
  const n = w.lo.length
  const out: Points = { lo: new Float32Array(cols), hi: new Float32Array(cols), rms: new Float32Array(cols), clipped: new Uint8Array(cols) }
  for (let c = 0; c < cols; c++) {
    const a = (c * n) / cols
    const z = ((c + 1) * n) / cols
    if (z - a >= 1) {
      let [lo, hi, rms, clipped] = [0, 0, 0, 0]
      for (let i = Math.floor(a); i < Math.min(n, Math.ceil(z)); i++) {
        lo = Math.max(lo, w.lo[i])
        hi = Math.max(hi, w.hi[i])
        rms = Math.max(rms, w.rms[i])
        clipped |= w.clipped[i]
      }
      out.lo[c] = lo
      out.hi[c] = hi
      out.rms[c] = rms
      out.clipped[c] = clipped
    } else {
      const f = Math.min(Math.max((a + z) / 2 - 0.5, 0), n - 1)
      const i0 = Math.floor(f)
      const i1 = Math.min(n - 1, i0 + 1)
      const k = f - i0
      out.lo[c] = w.lo[i0] * (1 - k) + w.lo[i1] * k
      out.hi[c] = w.hi[i0] * (1 - k) + w.hi[i1] * k
      out.rms[c] = w.rms[i0] * (1 - k) + w.rms[i1] * k
      out.clipped[c] = k < 0.5 ? w.clipped[i0] : w.clipped[i1]
    }
  }
  return out
}

/** Draw `w` into `c` (its pixels set already) as the app draws a clip's
 *  sound: mirrored round the middle, the peaks a lighter outline, the
 *  loudness solid inside it, a red tick at the top and bottom where it
 *  clips. At least a hairline, so silence still reads as a track. */
export function drawWave(c: HTMLCanvasElement, w: Points, color: string) {
  const g = c.getContext('2d')
  if (!g) return
  const dpr = devicePixelRatio
  g.clearRect(0, 0, c.width, c.height)
  const cols = c.width
  const col = columns(w, cols)
  const mid = c.height / 2
  const half = c.height / 2 - 2 * dpr
  const hair = 0.5 * dpr
  const top = (i: number) => Math.min(mid - col.hi[i] * half, mid - hair)
  const bottom = (i: number) => Math.max(mid + col.lo[i] * half, mid + hair)
  const body = (i: number) => Math.min(col.rms[i] * half, mid - top(i), bottom(i) - mid)
  const shape = (up: (i: number) => number, down: (i: number) => number) => {
    g.beginPath()
    g.moveTo(0, up(0))
    for (let i = 0; i < cols; i++) g.lineTo(i + 0.5, up(i))
    g.lineTo(cols, up(cols - 1))
    g.lineTo(cols, down(cols - 1))
    for (let i = cols - 1; i >= 0; i--) g.lineTo(i + 0.5, down(i))
    g.lineTo(0, down(0))
    g.closePath()
    g.fill()
  }
  g.fillStyle = color
  g.globalAlpha = 0.55
  shape(top, bottom)
  g.globalAlpha = 1
  shape(
    (i) => mid - body(i),
    (i) => mid + body(i),
  )
  g.fillStyle = '#ff5050'
  const tick = Math.max(1, dpr)
  for (let i = 0; i < cols; i++) {
    if (!col.clipped[i]) continue
    g.fillRect(i, 0, tick, 3 * dpr)
    g.fillRect(i, c.height - 3 * dpr, tick, 3 * dpr)
  }
}
