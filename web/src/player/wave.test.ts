import { describe, expect, it } from 'vitest'
import { columns, parseWave, type Points } from './wave'

const bytes = (...b: number[]) => new Uint8Array(b).buffer

describe('a clip’s waveform', () => {
  it('reads the bytes the app sends', () => {
    expect(parseWave(bytes(1))).toBe('silent')
    expect(parseWave(bytes(2, 0, 0, 0))).toBeNull()
    expect(parseWave(bytes(1, 0, 0))).toBeNull()
    // -63 and 63 (half the height), loudness 51; then a point that clips.
    const w = parseWave(bytes(1, 256 - 63, 63, 51, 129, 127, 255)) as Points
    expect([...w.lo].map((v) => +v.toFixed(2))).toEqual([0.5, 1])
    expect([...w.hi].map((v) => +v.toFixed(2))).toEqual([0.5, 1])
    expect([...w.rms].map((v) => +v.toFixed(2))).toEqual([0.2, 1])
    expect([...w.clipped]).toEqual([0, 1])
  })

  it('fits any width: the loudest under a column, or read between points', () => {
    const w: Points = { lo: new Float32Array([0, 1, 0, 0]), hi: new Float32Array([0, 0, 0.5, 0]), rms: new Float32Array([0, 0.2, 0.1, 0]), clipped: new Uint8Array([0, 1, 0, 0]) }
    const two = columns(w, 2)
    expect([...two.lo]).toEqual([1, 0])
    expect([...two.hi]).toEqual([0, 0.5])
    expect([...two.clipped]).toEqual([1, 0])
    const eight = columns(w, 8)
    expect(eight.lo.length).toBe(8)
    // Column 2's middle is three quarters of the way from point 0's middle
    // (lo 0) to point 1's (lo 1).
    expect(eight.lo[2]).toBeCloseTo(0.75)
    expect(Math.max(...eight.lo)).toBeLessThanOrEqual(1)
  })
})
