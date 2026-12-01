import { describe, expect, it } from 'vitest'
import { boxBlur, compose, lightOf } from './glassPicture'

describe('the glass picture', () => {
  it('blurs without losing light, evenly both ways', () => {
    const w = 21
    const h = 1
    const buf = new Float32Array(w * h * 4)
    buf[10 * 4] = 1
    buf[10 * 4 + 3] = 1
    boxBlur(buf, w, h, 3, true)
    const sum = Array.from({ length: w }, (_, i) => buf[i * 4]).reduce((a, b) => a + b, 0)
    expect(sum).toBeCloseTo(1, 5)
    expect(buf[7 * 4]).toBeCloseTo(1 / 7, 5)
    expect(buf[13 * 4]).toBeCloseTo(1 / 7, 5)
    expect(buf[6 * 4]).toBe(0)
  })

  it('is the card’s own colour where no light reaches', () => {
    const out = compose(new Float32Array(4 * 4 * 4), 4, 4, [30, 31, 35], true)
    for (let i = 0; i < out.length; i += 4) {
      expect(Math.abs(out[i] - 30)).toBeLessThanOrEqual(1)
      expect(Math.abs(out[i + 1] - 31)).toBeLessThanOrEqual(1)
      expect(Math.abs(out[i + 2] - 35)).toBeLessThanOrEqual(1)
      expect(out[i + 3]).toBe(255)
    }
  })

  it('lays the light, more colourful, over the card where it reaches', () => {
    const light = lightOf(new Uint8ClampedArray([200, 60, 60, 255]))
    const [r, g, b] = compose(light, 1, 1, [30, 31, 35], true)
    expect(r).toBeGreaterThan(200)
    expect(g).toBeLessThan(60)
    expect(b).toBeLessThan(60)
  })
})
