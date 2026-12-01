// The player's timeline, as the app's (`viewer.rs`, `transport.rs`): the
// ruler (ticks, times, and the clip's moments pinned on it: kills, and your
// markers in amber), the filmstrip, what's still to play dimmed, and the
// playhead through it. Press anywhere below the ruler to go there (it stays
// paused while held, and a drag scrubs). Hovering the filmstrip shows the
// picture there.

import { BookmarkSimple, CrosshairSimple } from '@phosphor-icons/react'
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { timecode } from '../format'
import type { Pin } from '../library/model'
import { Tip } from '../ui/Tip'
import { filmstrip } from './filmstrip'
import { drawWave, type Wave } from './wave'

/** The ruler's and the filmstrip's heights, as the app's. */
const RULER_H = 26
const LANE_H = 56

/** The ruler's step: the first that puts its times at least 70 px apart. */
export function rulerStep(length: number, width: number): number {
  const perSecond = width / Math.max(length, 1e-9)
  return [1 / 60, 0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find((s) => s * perSecond >= 70) ?? 1200
}

/** A time on the ruler, as the app writes it: `0:05`, or `0:01.50` when the
 *  times are under a second apart. */
export function rulerLabel(t: number, step: number): string {
  const s = Math.max(t, 0)
  if (step < 1) return `${Math.floor(s / 60)}:${(s % 60).toFixed(2).padStart(5, '0')}`
  const r = Math.round(s)
  return `${Math.floor(r / 60)}:${String(r % 60).padStart(2, '0')}`
}

/** How many pictures the filmstrip has: each no wider than its picture at
 *  the lane's height, so only the sides are ever trimmed. */
export function stripCount(width: number, aspect: number): number {
  const picture = LANE_H * (aspect > 0 ? aspect : 16 / 9)
  return Math.max(1, Math.ceil(width / picture))
}

let measurer: CanvasRenderingContext2D | null = null

/** How wide a time on the ruler is, in px. */
function labelWidth(text: string): number {
  measurer ??= document.createElement('canvas').getContext('2d')
  if (!measurer) return text.length * 6
  measurer.font = '400 11px "Hanken Grotesk", system-ui, sans-serif'
  return measurer.measureText(text).width
}

type Props = {
  /** How long it is and where it's at, in seconds. */
  length: number
  time: number
  pins: Pin[]
  /** The video the filmstrip's pictures come from, and its shape. */
  src: string
  aspect: number
  /** Its sound, drawn under the filmstrip (none: no lane). */
  wave: Wave | null
  onSeek: (t: number) => void
  onScrub: (holding: boolean) => void
  onPinMenu: (pin: Pin, at: { x: number; y: number }) => void
}

export function Timeline({ length, time, pins, src, aspect, wave, onSeek, onScrub, onPinMenu }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const strip = useRef<HTMLCanvasElement>(null)
  const sound = useRef<HTMLCanvasElement>(null)
  const dark = useDark()
  const [width, setWidth] = useState(0)
  const [hover, setHover] = useState<number | null>(null)
  const dragging = useRef(false)
  // The filmstrip's places, and the pictures in them as they come.
  const [count, setCount] = useState(0)
  const [pics, setPics] = useState<(HTMLCanvasElement | undefined)[]>([])
  const lengthNow = useRef(length)
  lengthNow.current = length

  useLayoutEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(([e]) => setWidth(e.contentRect.width))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // As many places as fit, worked out again once a resize has settled.
  useEffect(() => {
    if (!width) return
    const want = stripCount(width, aspect)
    if (count === 0) {
      setCount(want)
      return
    }
    if (want === count) return
    const t = window.setTimeout(() => setCount(want), 400)
    return () => window.clearTimeout(t)
  }, [width, aspect, count])

  // The pictures: each place shows the frame in its middle, there as soon
  // as it's ready; until then the place stays empty.
  useEffect(() => {
    if (!count) return
    setPics([])
    const stop = new AbortController()
    const len = lengthNow.current
    const times = Array.from({ length: count }, (_, i) => ((i + 0.5) * len) / count)
    const t = window.setTimeout(() => {
      void filmstrip(src, times, LANE_H, stop.signal, (i, pic) =>
        setPics((p) => {
          const next = p.slice()
          next[i] = pic
          return next
        }),
      )
    }, 600)
    return () => {
      window.clearTimeout(t)
      stop.abort()
    }
  }, [src, count])

  // Each over its own stretch, cropped to fill it (only the sides), or
  // whole and centred where the stretch is wider than the picture.
  useEffect(() => {
    const c = strip.current
    if (!c || !width) return
    const dpr = devicePixelRatio
    c.width = Math.round(width * dpr)
    c.height = Math.round(LANE_H * dpr)
    const g = c.getContext('2d')
    if (!g) return
    g.clearRect(0, 0, c.width, c.height)
    const n = Math.max(count, 1)
    const cell = c.width / n
    pics.forEach((pic, i) => {
      if (!pic) return
      const x0 = i * cell
      const natural = (c.height * pic.width) / pic.height
      if (cell > natural) g.drawImage(pic, x0 + (cell - natural) / 2, 0, natural, c.height)
      else {
        const sw = (pic.height * cell) / c.height
        g.drawImage(pic, (pic.width - sw) / 2, 0, sw, pic.height, x0, 0, cell, c.height)
      }
    })
  }, [pics, width, count])

  // The sound, as the app draws it, in its colour for the theme.
  useEffect(() => {
    const c = sound.current
    if (!c || !width || !wave || wave === 'silent') return
    c.width = Math.round(width * devicePixelRatio)
    c.height = Math.round(48 * devicePixelRatio)
    drawWave(c, wave, getComputedStyle(c).getPropertyValue('--wave').trim() || '#aab6d6')
  }, [wave, width, dark])

  const x = (t: number) => (length > 0 ? (t / length) * width : 0)

  // The ruler: a time every so often (at least 70 px apart), each just right
  // of its tick, smaller ticks between. A pin over a time hides it, and one
  // that doesn't fit before the end isn't drawn.
  const marks = useMemo(() => {
    const majors: { t: number; x: number; label: string | null }[] = []
    const minors: number[] = []
    if (!width || !(length > 0)) return { majors, minors }
    const step = rulerStep(length, width)
    const between = step >= 1 ? 5 : 2
    const pinXs = pins.map((p) => (p.t / length) * width)
    const stepPx = (step / length) * width
    for (let k = 0; k <= 10_000; k++) {
      const t = k * step
      if (t > length + 1e-9) break
      const at = (t / length) * width
      const text = rulerLabel(t, step)
      const w = labelWidth(text)
      const fits = at + 4 + w <= width + 10
      const covered = pinXs.some((px) => px >= at + 4 - 12 && px <= at + 4 + w + 12)
      majors.push({ t, x: at, label: fits && !covered ? text : null })
      for (let m = 1; m < between; m++) {
        const xm = at + (stepPx * m) / between
        if (xm > 0 && xm < width) minors.push(xm)
      }
    }
    return { majors, minors }
  }, [width, length, pins])

  const tOf = (clientX: number) => {
    const r = box.current?.getBoundingClientRect()
    if (!r || !(length > 0)) return 0
    return Math.min(length, Math.max(0, ((clientX - r.left) / r.width) * length))
  }

  const down = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    dragging.current = true
    setHover(null)
    onScrub(true)
    onSeek(tOf(e.clientX))
  }
  const move = (e: ReactPointerEvent<HTMLDivElement>) => {
    const t = tOf(e.clientX)
    if (dragging.current) onSeek(t)
    else if (e.pointerType === 'mouse') setHover(t)
  }
  const up = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragging.current) return
    dragging.current = false
    e.currentTarget.releasePointerCapture(e.pointerId)
    onScrub(false)
  }

  return (
    <div className={wave ? 'timeline with-sound' : 'timeline'} ref={box}>
      <div className="ruler">
        {marks.minors.map((m) => (
          <span key={`m${m}`} className="tick minor" style={{ left: m }} />
        ))}
        {marks.majors.map((m) => (
          <Fragment key={m.t}>
            <span className="tick" style={{ left: m.x }} />
            {m.label && (
              <span className="ruler-label" style={{ left: m.x + 4 }}>
                {m.label}
              </span>
            )}
          </Fragment>
        ))}
        {pins.map((p) => (
          <Tip key={`${p.kind}${p.t}`} text={`${p.label} at ${timecode(p.t)}`}>
            <button
              type="button"
              className={p.kind === 'kill' ? 'pin kill' : 'pin marker'}
              style={{ left: x(p.t) }}
              onClick={() => onSeek(p.t)}
              onContextMenu={(e) => {
                e.preventDefault()
                onPinMenu(p, { x: e.clientX, y: e.clientY })
              }}
            >
              {p.kind === 'kill' ? <CrosshairSimple size={12} weight="bold" /> : <BookmarkSimple size={11} weight="fill" />}
            </button>
          </Tip>
        ))}
      </div>
      <div
        className="lane-area"
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        onPointerLeave={() => setHover(null)}
        role="slider"
        aria-label="Where in the clip"
        aria-valuemin={0}
        aria-valuemax={Math.round(length)}
        aria-valuenow={Math.round(time)}
        aria-valuetext={timecode(time)}
        tabIndex={-1}
      >
        <div className="lanes">
          <canvas className="strip" ref={strip} />
          <span className="unplayed" style={{ left: x(time) }} />
        </div>
        {wave && (
          <div className="sound">
            {wave === 'silent' ? <span className="no-sound">No sound</span> : <canvas className="wave" ref={sound} />}
            <span className="unplayed" style={{ left: x(time) }} />
          </div>
        )}
      </div>
      <Playhead x={x(time)} />
      {hover !== null && width > 0 && <Preview t={hover} x={x(hover)} width={width} aspect={aspect} pic={nearest(pics, count, length, hover)} />}
    </div>
  )
}

/** Whether the page is dark now (the sound's colour follows it). */
function useDark() {
  const q = '(prefers-color-scheme: dark)'
  const [dark, setDark] = useState(() => window.matchMedia(q).matches)
  useEffect(() => {
    const m = window.matchMedia(q)
    const on = () => setDark(m.matches)
    m.addEventListener('change', on)
    return () => m.removeEventListener('change', on)
  }, [])
  return dark
}

/** The picture nearest `t` there is so far. */
function nearest(pics: (HTMLCanvasElement | undefined)[], count: number, length: number, t: number) {
  if (!count || !(length > 0)) return undefined
  const at = Math.min(count - 1, Math.max(0, Math.floor((t / length) * count)))
  for (let d = 0; d < count; d++) {
    const found = pics[at - d] ?? pics[at + d]
    if (found) return found
  }
  return undefined
}

/** The playhead: a line with a tab at its top, on whole pixels (between
 *  them, it shimmered as it moved). */
function Playhead({ x }: { x: number }) {
  const at = Math.round(x * devicePixelRatio) / devicePixelRatio
  return (
    <span className="playhead" style={{ transform: `translateX(${at}px)` }} aria-hidden>
      <svg className="playhead-tab" width="12" height="10" viewBox="0 0 12 10">
        <path d="M0 0H12V5.5L6 10L0 5.5Z" />
      </svg>
    </span>
  )
}

/** The picture at the pointer in a small frame above the timeline, with its
 *  time under it, as the app shows it. */
function Preview({ t, x, width, aspect, pic }: { t: number; x: number; width: number; aspect: number; pic: HTMLCanvasElement | undefined }) {
  const c = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    const el = c.current
    if (!el || !pic) return
    el.width = pic.width
    el.height = pic.height
    el.getContext('2d')?.drawImage(pic, 0, 0)
  }, [pic])
  const w = Math.min(200, (width + 28) * 0.35)
  const h = w / (aspect > 0 ? aspect : 16 / 9)
  const left = Math.min(Math.max(x - w / 2, 0), Math.max(0, width - w))
  const top = RULER_H - 40 - h
  return (
    <>
      <div className="preview" style={{ left, top, width: w, height: h }}>
        {pic && <canvas ref={c} />}
      </div>
      <span className="preview-time tnum" style={{ left: left + w / 2, top: top + h + 14 }}>
        {timecode(t)}
      </span>
    </>
  )
}
