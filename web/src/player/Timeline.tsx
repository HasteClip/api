// The player's timeline, as the app's (`transport.rs`): the ruler with the
// clip's moments pinned on it (kills, and your markers in amber), the
// filmstrip, the part already played and the playhead. Press anywhere below
// the ruler to go there (it stays paused while held, and drags scrub);
// scrolling scrubs too. Hovering shows the frame there.

import { BookmarkSimple, Crosshair } from '@phosphor-icons/react'
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { shortTime, timecode } from '../format'
import type { Pin } from '../library/model'
import { Tip } from '../ui/Tip'
import type { Frame } from './filmstrip'

/** The ruler's step: labels at least 70 px apart. */
function step(length: number, width: number) {
  const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600]
  return steps.find((s) => (s / length) * width >= 70) ?? 600
}

type Props = {
  length: number
  time: number
  frames: Frame[]
  pins: Pin[]
  onSeek: (t: number) => void
  onScrub: (holding: boolean) => void
  onPinMenu: (pin: Pin, at: { x: number; y: number }) => void
}

export function Timeline({ length, time, frames, pins, onSeek, onScrub, onPinMenu }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const strip = useRef<HTMLCanvasElement>(null)
  const [width, setWidth] = useState(0)
  const [hover, setHover] = useState<number | null>(null)
  const dragging = useRef(false)

  useEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(([e]) => setWidth(e.contentRect.width))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // The filmstrip: frames edge to edge, each cropped to its share.
  useEffect(() => {
    const c = strip.current
    if (!c || !width) return
    const h = c.clientHeight
    c.width = width * devicePixelRatio
    c.height = h * devicePixelRatio
    const g = c.getContext('2d')
    if (!g || !frames.length) return
    g.clearRect(0, 0, c.width, c.height)
    const tile = c.width / frames.length
    frames.forEach((f, i) => {
      const src = f.pic
      const want = tile / c.height
      const have = src.width / src.height
      const sw = have > want ? src.height * want : src.width
      const sh = have > want ? src.height : src.width / want
      g.drawImage(src, (src.width - sw) / 2, (src.height - sh) / 2, sw, sh, Math.round(i * tile), 0, Math.ceil(tile), c.height)
    })
  }, [frames, width])

  const tOf = (clientX: number) => {
    const r = box.current?.getBoundingClientRect()
    if (!r || !length) return 0
    return Math.min(length, Math.max(0, ((clientX - r.left) / r.width) * length))
  }

  const down = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    dragging.current = true
    onScrub(true)
    onSeek(tOf(e.clientX))
  }
  const move = (e: ReactPointerEvent<HTMLDivElement>) => {
    const t = tOf(e.clientX)
    if (e.pointerType === 'mouse') setHover(t)
    if (dragging.current) onSeek(t)
  }
  const up = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!dragging.current) return
    dragging.current = false
    e.currentTarget.releasePointerCapture(e.pointerId)
    onScrub(false)
  }

  const x = (t: number) => (length ? (t / length) * width : 0)
  const every = step(length, width || 1)
  const labels: number[] = []
  for (let t = every; t < length - every / 3; t += every) labels.push(t)
  const nearPin = (t: number) => pins.some((p) => Math.abs(x(p.t) - x(t)) < 22)
  const preview = hover !== null && frames.length ? frames.reduce((a, b) => (Math.abs(b.t - hover) < Math.abs(a.t - hover) ? b : a)) : null

  return (
    <div className="timeline" ref={box} onPointerLeave={() => setHover(null)}>
      <div className="ruler">
        <span className="ruler-label" style={{ left: 0 }}>
          0:00
        </span>
        {labels
          .filter((t) => !nearPin(t))
          .map((t) => (
            <span key={t} className="ruler-label" style={{ left: x(t) }}>
              {shortTime(t)}
            </span>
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
              {p.kind === 'kill' ? <Crosshair size={12} weight="bold" /> : <BookmarkSimple size={11} weight="fill" />}
            </button>
          </Tip>
        ))}
      </div>
      <div
        className="lanes"
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        role="slider"
        aria-label="Where in the clip"
        aria-valuemin={0}
        aria-valuemax={Math.round(length)}
        aria-valuenow={Math.round(time)}
        aria-valuetext={timecode(time)}
        tabIndex={-1}
      >
        <canvas className="strip" ref={strip} />
        <span className="unplayed" style={{ left: x(time) }} />
      </div>
      <span className="playhead" style={{ transform: `translateX(${x(time)}px)` }} />
      {hover !== null && (
        <div className="preview" style={{ left: Math.min(Math.max(x(hover), 100), width - 100) }}>
          {preview && <PreviewPic frame={preview} />}
          <span className="preview-time tnum">{timecode(hover)}</span>
        </div>
      )}
    </div>
  )
}

function PreviewPic({ frame }: { frame: Frame }) {
  const c = useRef<HTMLCanvasElement>(null)
  useEffect(() => {
    const el = c.current
    if (!el) return
    el.width = frame.pic.width
    el.height = frame.pic.height
    el.getContext('2d')?.drawImage(frame.pic, 0, 0)
  }, [frame])
  return <canvas ref={c} className="preview-pic" />
}
