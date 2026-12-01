// The stage's light and the picture's shadow, as the app's stage has them
// (`transport::stage`): the light (`ambient.ts`) over the picture's shape
// grown past the stage on every side, so what's at the picture's edges
// spreads out to the stage's, kept dark; and a soft shadow under the
// picture. Live with the video: every frame it shows is taken in as it's
// shown (the thumbnail's light until there's one).

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react'
import { paletteRgb } from '../ui/dark'
import { Ambient } from './ambient'

/** The light covers the stage this much past the picture's shape. */
const COVER = 1.15
/** The light's canvas is never bigger than this (it's a wash: drawn larger
 *  it looks the same). */
const MOST = 2048

type Props = {
  video: RefObject<HTMLVideoElement | null>
  /** The video's address: a new one is a new video element. */
  src: string
  poster: string | null
  /** The dark palette (the stage is kept darker in it). */
  dark: boolean
}

type Box = { x: number; y: number; w: number; h: number }

export function StageLight({ video, src, poster, dark }: Props) {
  const box = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  const ambient = useRef<Ambient | null>(null)
  const [stage, setStage] = useState<{ w: number; h: number } | null>(null)
  const [shape, setShape] = useState<[number, number] | null>(null)
  const [lit, setLit] = useState(false)
  const litNow = useRef(false)
  const [gl, setGl] = useState<'yes' | 'no' | undefined>()
  // What a frame is drawn with (read as each one comes, not re-subscribed).
  const look = useRef({ stage: [10, 10, 11] as [number, number, number], dark })

  useLayoutEffect(() => {
    look.current = { stage: paletteRgb('--stage'), dark }
    if (ambient.current?.ready) ambient.current.draw(look.current.stage, dark)
  }, [dark])

  // WebGL 2, once; without it, the thumbnail's light (below).
  useEffect(() => {
    const cv = canvas.current
    if (!cv) return
    const a = Ambient.on(cv)
    ambient.current = a
    setGl(a ? 'yes' : 'no')
    const lost = (e: Event) => {
      e.preventDefault()
      ambient.current = null
      setGl('no')
    }
    cv.addEventListener('webglcontextlost', lost)
    return () => {
      cv.removeEventListener('webglcontextlost', lost)
      a?.dispose()
      ambient.current = null
    }
  }, [])

  // The stage's size.
  useEffect(() => {
    const el = box.current
    if (!el) return
    const ro = new ResizeObserver(([e]) => setStage({ w: e.contentRect.width, h: e.contentRect.height }))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])

  // Every frame the video shows, as it's shown; the thumbnail before then.
  useEffect(() => {
    const v = video.current
    if (!v || gl !== 'yes') return
    let stopped = false
    // A frame of this video yet (the thumbnail's light is for before then).
    let framed = false
    const take = (from: HTMLVideoElement | HTMLImageElement, fresh = false) => {
      const a = ambient.current
      if (!a || stopped) return
      if (from === v) framed = true
      a.take(from, fresh)
      a.draw(look.current.stage, look.current.dark)
      if (!litNow.current) {
        litNow.current = true
        setLit(true)
      }
    }
    const sized = () => {
      if (v.videoWidth && v.videoHeight) setShape([v.videoWidth, v.videoHeight])
    }
    sized()
    v.addEventListener('loadedmetadata', sized)
    v.addEventListener('resize', sized)
    // The thumbnail's light, until the video has a frame.
    if (poster) {
      const img = new Image()
      img.onload = () => {
        if (framed) return
        setShape((s) => s ?? [img.naturalWidth, img.naturalHeight])
        take(img, true)
      }
      img.src = poster
    }
    let handle = 0
    let raf = 0
    if (typeof v.requestVideoFrameCallback === 'function') {
      const shown = () => {
        take(v)
        if (!stopped) handle = v.requestVideoFrameCallback(shown)
      }
      handle = v.requestVideoFrameCallback(shown)
    } else {
      // No word of each frame: each screen frame while it plays, and once
      // after a jump.
      const tick = () => {
        if (!v.paused && !v.ended && v.readyState >= 2) take(v)
        raf = requestAnimationFrame(tick)
      }
      raf = requestAnimationFrame(tick)
      const once = () => take(v)
      v.addEventListener('seeked', once)
      v.addEventListener('loadeddata', once)
    }
    return () => {
      stopped = true
      v.removeEventListener('loadedmetadata', sized)
      v.removeEventListener('resize', sized)
      if (handle) v.cancelVideoFrameCallback(handle)
      cancelAnimationFrame(raf)
    }
  }, [video, src, poster, gl])

  // Where the picture is (fitted, whole) and where its light goes.
  let picture: Box | null = null
  let light: Box | null = null
  if (stage && shape && stage.w > 0 && stage.h > 0) {
    const [vw, vh] = shape
    const fit = Math.min(stage.w / vw, stage.h / vh)
    const cover = Math.max(stage.w / vw, stage.h / vh) * COVER
    picture = { w: vw * fit, h: vh * fit, x: (stage.w - vw * fit) / 2, y: (stage.h - vh * fit) / 2 }
    light = { w: vw * cover, h: vh * cover, x: (stage.w - vw * cover) / 2, y: (stage.h - vh * cover) / 2 }
  }

  // The canvas as big as the light (in CSS pixels, at most `MOST`), drawn
  // again when that changes (a new size clears it).
  useLayoutEffect(() => {
    const cv = canvas.current
    if (!cv || !light) return
    const k = Math.min(1, MOST / Math.max(light.w, light.h))
    const w = Math.max(1, Math.round(light.w * k))
    const h = Math.max(1, Math.round(light.h * k))
    if (cv.width !== w || cv.height !== h) {
      cv.width = w
      cv.height = h
      ambient.current?.draw(look.current.stage, look.current.dark)
    }
  })

  const place = (b: Box | null) => (b ? { left: b.x, top: b.y, width: b.w, height: b.h } : { display: 'none' })
  return (
    <div className="stage-light" ref={box} aria-hidden>
      <canvas ref={canvas} style={{ ...place(light), visibility: lit && gl === 'yes' ? undefined : 'hidden' }} />
      {gl === 'no' && poster && <img className="stage-glow" src={poster} alt="" />}
      {(lit || gl === 'no') && <div className="stage-shadow" style={place(picture)} />}
    </div>
  )
}
