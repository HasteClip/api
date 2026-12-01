// Which of a cloud clip's versions plays: the clip itself, or its lighter
// version (720p, made when it's backed up, for slower connections, chats
// and browsers that can't play the clip). Auto plays the clip itself,
// unless this browser can't, the connection is known to be too slow for
// it, or it stalls; a version chosen in Quality is kept on this device.
// The share page's player does the same (`static/clip.js`): keep them alike.

export type Version = 'original' | 'light'
export type Choice = 'auto' | Version

const QUALITY = 'hasteclip:player-quality'
const SLOW = 'hasteclip:player-slow'

/** How long a stall counts against a bitrate on this device: after that,
 *  Auto tries the clip itself again (the connection may have changed). */
export const SLOW_FOR_MS = 15 * 60 * 1000

export function readChoice(): Choice {
  try {
    const c = localStorage.getItem(QUALITY)
    if (c === 'auto' || c === 'original' || c === 'light') return c
  } catch {
    // Not kept, then.
  }
  return 'auto'
}

export function saveChoice(c: Choice) {
  try {
    localStorage.setItem(QUALITY, c)
  } catch {
    // Not kept, then.
  }
}

/** The clip itself stalled lately at this bitrate (kbit/s). */
export type Struggle = { kbps: number; at: number }

export function readStruggle(): Struggle | null {
  try {
    const s = JSON.parse(localStorage.getItem(SLOW) ?? '') as Struggle
    if (typeof s.kbps === 'number' && typeof s.at === 'number') return s
  } catch {
    // None, then.
  }
  return null
}

export function saveStruggle(s: Struggle) {
  try {
    localStorage.setItem(SLOW, JSON.stringify(s))
  } catch {
    // Not kept, then.
  }
}

/** A picture's name: its shorter side, as video sites name them ("1440p",
 *  "720p"). `null` when its size isn't known. */
export function pictureName(w: number | null | undefined, h: number | null | undefined): string | null {
  return w && h ? `${Math.min(w, h)}p` : null
}

/** A file's bitrate in kbit/s: its bytes over its length. */
export const kbpsOf = (bytes: number | null | undefined, ms: number) => (bytes && ms > 0 ? (bytes * 8) / ms : 0)

/** What a browser is asked about each codec the app names (ffprobe's
 *  names): H.264 plays everywhere. */
const ASK: Record<string, string> = {
  av1: 'video/mp4; codecs="av01.0.08M.08"',
  hevc: 'video/mp4; codecs="hvc1.1.6.L120.90"',
  vp9: 'video/mp4; codecs="vp09.00.40.08"',
}

/** A codec as people know it, for saying which one a browser lacks. */
export function codecName(codec: string | null | undefined): string | null {
  return { av1: 'AV1', hevc: 'HEVC', vp9: 'VP9' }[codec ?? ''] ?? null
}

/** Whether this browser plays video in `codec` (`canPlay` is a video
 *  element's `canPlayType`). One not known is tried: if it fails, the
 *  lighter version plays instead. */
export function playsCodec(codec: string | null | undefined, canPlay: (type: string) => string): boolean {
  const ask = ASK[codec ?? '']
  return !ask || canPlay(ask) !== ''
}

/** What the browser says of its connection (Chrome, Edge and Android do;
 *  Safari and Firefox say nothing). */
export type Connection = { saveData?: boolean; effectiveType?: string }

/** Whether the connection is known to be too slow for the clip itself:
 *  Data Saver is on, or it's as slow as 2G. Chrome's guess at its speed
 *  (`downlink`) isn't trusted: a fresh one said 1.75 Mbit/s on a fast line,
 *  and the clip would have opened soft for nothing. A stall says it
 *  instead. */
export function tooSlow(c: Connection | null | undefined): boolean {
  return !!c && (!!c.saveData || c.effectiveType === 'slow-2g' || c.effectiveType === '2g')
}

/** Where Auto starts: the clip itself, unless the browser can't play it,
 *  the connection is known to be too slow for it, or one about as heavy
 *  stalled on this device lately. */
export function autoStart(o: {
  kbps: number
  playsOriginal: boolean
  connection?: Connection | null
  struggle?: Struggle | null
  now: number
}): Version {
  if (!o.playsOriginal || tooSlow(o.connection)) return 'light'
  const s = o.struggle
  if (s && o.now - s.at < SLOW_FOR_MS && o.kbps >= s.kbps * 0.8) return 'light'
  return 'original'
}

/** Waiting this long for the picture means the connection can't keep up:
 *  at the start (and just after a seek, which waits anyway), mid-play, and
 *  twice briefly within a short while. */
const START_MS = 4000
const STALL_MS = 2500
const BRIEF_MS = 500
const BRIEFS_WITHIN_MS = 20_000
const AFTER_SEEK_MS = 1500
/** Waiting, coming in at under half the speed it plays at for this long:
 *  it won't keep up, and needn't be waited out. */
const SLOW_RATE = 0.5
const SLOW_RATE_AFTER_MS = 1500

/** How many seconds are in past `t`, in the stretch that has it. */
export function aheadOf(buffered: { length: number; start(i: number): number; end(i: number): number }, t: number): number {
  for (let i = 0; i < buffered.length; i++) {
    if (buffered.start(i) <= t + 0.1 && t <= buffered.end(i)) return buffered.end(i) - t
  }
  return 0
}

/** How the video is doing each time it's looked at: playing, waiting for
 *  data while it should be playing, or not trying (paused, ended). */
export type Playback = 'playing' | 'waiting' | 'idle'

/** Watches the clip itself play under Auto (looked at a few times a
 *  second): `tick` is true once the connection plainly can't keep up. */
export class StallWatch {
  private since: number | null = null
  private fresh = true
  private began = false
  private seekedAt = Number.NEGATIVE_INFINITY
  private briefs: number[] = []
  private first: { at: number; ahead: number } | null = null

  /** It was sent somewhere else in the clip. */
  seeked(now: number) {
    this.seekedAt = now
  }

  /** `ahead`: how many seconds of it are in past where it is. */
  tick(now: number, p: Playback, ahead = 0): boolean {
    if (p === 'waiting') {
      if (this.since === null) {
        this.since = now
        this.fresh = !this.began || now - this.seekedAt < AFTER_SEEK_MS
        this.first = null
      }
      // From the first of it to come in, not before (its index may come first).
      if (ahead > 0 && this.first === null) this.first = { at: now, ahead }
      const f = this.first
      if (f && now - f.at >= SLOW_RATE_AFTER_MS && (ahead - f.ahead) / ((now - f.at) / 1000) < SLOW_RATE) return true
      return now - this.since >= (this.fresh ? START_MS : STALL_MS)
    }
    if (this.since !== null && p === 'playing' && !this.fresh && now - this.since >= BRIEF_MS) this.briefs.push(now)
    this.since = null
    if (p === 'playing') this.began = true
    this.briefs = this.briefs.filter((t) => now - t <= BRIEFS_WITHIN_MS)
    return this.briefs.length >= 2
  }
}
