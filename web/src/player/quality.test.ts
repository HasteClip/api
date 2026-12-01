import { describe, expect, it } from 'vitest'
import { aheadOf, autoStart, kbpsOf, pictureName, playsCodec, SLOW_FOR_MS, StallWatch, tooSlow, type Playback } from './quality'

describe('names', () => {
  it('names a picture by its shorter side', () => {
    expect(pictureName(2560, 1440)).toBe('1440p')
    expect(pictureName(1280, 720)).toBe('720p')
    expect(pictureName(1080, 1920)).toBe('1080p')
    expect(pictureName(null, 720)).toBeNull()
  })

  it('works out a bitrate from the size and length', () => {
    // A minute at the recording default, 40 Mbit/s: 300 MB.
    expect(kbpsOf(300_000_000, 60_000)).toBe(40_000)
    expect(kbpsOf(null, 60_000)).toBe(0)
  })
})

describe('what the browser plays', () => {
  const safariWithoutAv1 = (t: string) => (t.includes('av01') ? '' : 'maybe')
  it('plays H.264 everywhere, and asks about the rest', () => {
    expect(playsCodec('h264', () => '')).toBe(true)
    expect(playsCodec('av1', safariWithoutAv1)).toBe(false)
    expect(playsCodec('av1', () => 'probably')).toBe(true)
  })
  it('tries a codec it knows nothing of', () => {
    expect(playsCodec(null, () => '')).toBe(true)
    expect(playsCodec('prores', () => '')).toBe(true)
  })
})

describe('where Auto starts', () => {
  const now = 1_000_000_000
  const heavy = 40_000
  it('starts with the clip itself', () => {
    expect(autoStart({ kbps: heavy, playsOriginal: true, now })).toBe('original')
    // Chrome's guess at a fresh connection's speed isn't trusted: a stall
    // says it instead.
    expect(autoStart({ kbps: heavy, playsOriginal: true, connection: { effectiveType: '4g' }, now })).toBe('original')
    expect(autoStart({ kbps: heavy, playsOriginal: true, connection: { effectiveType: '3g' }, now })).toBe('original')
  })
  it('starts lighter where the clip itself won’t play or keep up', () => {
    expect(autoStart({ kbps: heavy, playsOriginal: false, now })).toBe('light')
    expect(autoStart({ kbps: heavy, playsOriginal: true, connection: { saveData: true }, now })).toBe('light')
    expect(autoStart({ kbps: heavy, playsOriginal: true, connection: { effectiveType: '2g' }, now })).toBe('light')
  })
  it('remembers a stall for a while, for clips about as heavy', () => {
    const struggle = { kbps: 40_000, at: now - 60_000 }
    expect(autoStart({ kbps: heavy, playsOriginal: true, struggle, now })).toBe('light')
    expect(autoStart({ kbps: 12_000, playsOriginal: true, struggle, now })).toBe('original')
    expect(autoStart({ kbps: heavy, playsOriginal: true, struggle: { ...struggle, at: now - SLOW_FOR_MS - 1 }, now })).toBe('original')
  })
  it('knows a slow connection only when it says so plainly', () => {
    expect(tooSlow(undefined)).toBe(false)
    expect(tooSlow({ effectiveType: '4g' })).toBe(false)
    expect(tooSlow({ effectiveType: 'slow-2g' })).toBe(true)
  })
})

describe('what’s in', () => {
  it('counts what’s in past where it is, in its own stretch', () => {
    const ranges = (r: [number, number][]) => ({ length: r.length, start: (i: number) => r[i][0], end: (i: number) => r[i][1] })
    expect(aheadOf(ranges([[0, 5], [10, 20]]), 2)).toBe(3)
    expect(aheadOf(ranges([[0, 5], [10, 20]]), 12)).toBe(8)
    expect(aheadOf(ranges([[0, 5]]), 7)).toBe(0)
  })
})

describe('stalls', () => {
  /** Runs a playback, a quarter second a step: true at the step the
   *  watch gives up on the clip itself, else false. */
  function run(steps: Playback[], seekAt: number[] = []): number | false {
    const w = new StallWatch()
    for (let i = 0; i < steps.length; i++) {
      if (seekAt.includes(i)) w.seeked(i * 250)
      if (w.tick(i * 250, steps[i])) return i
    }
    return false
  }
  const many = (p: Playback, n: number): Playback[] => Array<Playback>(n).fill(p)

  it('gives the start a little longer', () => {
    // A second and a half to start: fine.
    expect(run([...many('waiting', 6), ...many('playing', 40)])).toBe(false)
    // Four seconds without a picture: it can't keep up.
    expect(run(many('waiting', 20))).toBe(16)
  })
  it('gives up on a long stall mid-play', () => {
    expect(run([...many('playing', 8), ...many('waiting', 20)])).toBe(8 + 10)
  })
  it('gives up on two brief stalls close together, not far apart', () => {
    const brief = [...many('waiting', 3), ...many('playing', 8)]
    expect(run([...many('playing', 8), ...brief, ...brief])).toBe(8 + 11 + 3)
    expect(run([...many('playing', 8), ...brief, ...many('playing', 90), ...brief])).toBe(false)
  })
  it('gives up early on a clip coming in far slower than it plays', () => {
    const w = new StallWatch()
    // Its index first (nothing to play for a second), then 0.15 s a second.
    let gave: number | false = false
    for (let i = 0; i < 30 && gave === false; i++) {
      const t = i * 250
      const ahead = t < 1000 ? 0 : ((t - 1000) / 1000) * 0.15 + 0.05
      if (w.tick(t, 'waiting', ahead)) gave = t
    }
    expect(gave).toBe(2500)
    // Coming in faster than it plays, it's waited for as usual.
    const ok = new StallWatch()
    expect([0, 250, 500, 750, 1000, 1250, 1500, 1750, 2000].some((t) => ok.tick(t, 'waiting', (t / 1000) * 2))).toBe(false)
  })

  it('lets a seek wait', () => {
    // Three seconds after a seek: still a wait for the seek.
    expect(run([...many('playing', 8), ...many('waiting', 12), ...many('playing', 4)], [8])).toBe(false)
  })
  it('doesn’t count time paused', () => {
    expect(run([...many('playing', 8), ...many('waiting', 6), ...many('idle', 40), ...many('waiting', 6), ...many('playing', 8)])).toBe(false)
  })
})
