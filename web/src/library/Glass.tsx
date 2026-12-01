// The panel card's glass (`glassPicture.ts`), where it's seen from: in the grid's
// scrolling page, under the panel, at the card's place, seen through the
// card (around the card the panel covers it: `.glass` in library.css). Being
// part of the page that scrolls, it moves with the clips by the browser's own
// scrolling, in the very frame they move: never a step behind, however fast.
//
// Made again, as the app does, only when the clips near the card or the
// layout change, when pictures turn up (once they've stopped arriving: one
// blur for a burst of them), and when scrolling goes past the part it covers.

import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import { paletteRgb, useDark } from '../ui/dark'
import { AHEAD, RADIUS, REACH, SCALE, drawGlass, type Area, type Tile } from './glassPicture'

/** Pictures arrive in bursts: made again once none has for this long. */
const SETTLE = 300
/** While the window is being resized, the picture there stays until the
 *  size settles (blurred this much, being a little off can't be seen). */
const RESIZING = 150

type Props = {
  /** The page that scrolls, and its content (what the glass is placed in). */
  scroller: RefObject<HTMLDivElement | null>
  content: RefObject<HTMLDivElement | null>
  /** Changes whenever the clips shown or their places may have. */
  layout: string
}

export function Glass({ scroller, content, layout }: Props) {
  const dark = useDark()
  const back = useRef<HTMLDivElement>(null)
  const canvas = useRef<HTMLCanvasElement>(null)
  // What the picture there was made from, and the part of the grid it covers.
  const made = useRef<{ sig: string; covers: [number, number] } | null>(null)
  const loading = useRef(new Map<string, HTMLImageElement>())
  const frame = useRef(0)
  const timer = useRef(0)

  const make = useCallback(() => {
    frame.current = 0
    const sc = scroller.current
    const ct = content.current
    const card = document.querySelector<HTMLElement>('.panel .glass')
    const bk = back.current
    const cv = canvas.current
    if (!sc || !ct || !card || !bk || !cv) return
    const c = ct.getBoundingClientRect()
    const s = sc.getBoundingClientRect()
    const k = card.getBoundingClientRect()
    // The card's place in the grid's terms (its left edge is the content's).
    const left = k.left - c.left
    bk.style.left = `${left}px`
    bk.style.width = `${k.width}px`
    const view: [number, number] = [s.top - c.top, s.bottom - c.top]
    const screen = view[1] - view[0]
    const was = made.current
    // Scrolled past the part it covers: made for the part around the view.
    const span: [number, number] = was && view[0] >= was.covers[0] && view[1] <= was.covers[1] ? was.covers : [view[0] - screen * AHEAD, view[1] + screen * AHEAD]
    const tiles: (Tile & { key: string })[] = []
    let waiting = false
    for (const pic of ct.querySelectorAll<HTMLElement>('.card-pic')) {
      const r = pic.getBoundingClientRect()
      const x = r.left - c.left
      const y = r.top - c.top
      if (x >= REACH || y + r.height < span[0] - RADIUS || y > span[1] + RADIUS) continue
      const img = pic.querySelector('img')
      let picture: HTMLImageElement | null = null
      if (img?.src) {
        if (img.complete && img.naturalWidth > 0) picture = img
        else {
          // Not loaded yet (a lazy one further down): fetched for the glass.
          let l = loading.current.get(img.src)
          if (!l) {
            l = new Image()
            l.decoding = 'async'
            l.onload = l.onerror = () => {
              window.clearTimeout(timer.current)
              timer.current = window.setTimeout(make, SETTLE)
            }
            l.src = img.src
            loading.current.set(img.src, l)
          }
          // In, or never will be (then it has no picture, as a clip without one).
          if (l.complete) picture = l.naturalWidth > 0 ? l : null
          else waiting = true
        }
      }
      tiles.push({ x, y, w: r.width, h: r.height, picture, key: `${img?.src ?? ''}@${Math.round(x)},${Math.round(y)},${Math.round(r.width)}:${picture ? 1 : 0}` })
    }
    const sig = [dark, Math.round(left), Math.round(k.width), Math.round(span[0]), Math.round(span[1]), ...tiles.map((t) => t.key)].join('|')
    if (was?.sig === sig) return
    // Pictures still on their way: the one there stays until they're in,
    // unless there's none yet (then it's made now, and again when they are).
    if (waiting && was && was.covers === span) return
    made.current = { sig, covers: span }
    if (!tiles.length) {
      cv.style.display = 'none'
      return
    }
    const top = Math.max(span[0], 0) - RADIUS
    // No taller than a canvas may be.
    const bottom = Math.min(span[1] + RADIUS, top + 8000 / SCALE)
    const area: Area = { left, top, right: REACH, bottom }
    drawGlass(cv, tiles, area, paletteRgb('--raise'), dark)
    cv.style.display = ''
    cv.style.top = `${top}px`
    cv.style.width = `${cv.width / SCALE}px`
    cv.style.height = `${cv.height / SCALE}px`
  }, [scroller, content, dark])

  const soon = useCallback(() => {
    if (!frame.current) frame.current = requestAnimationFrame(make)
  }, [make])

  // The clips, their places or the palette changed.
  useLayoutEffect(() => {
    made.current = made.current && { ...made.current, sig: '' }
    soon()
  }, [layout, dark, soon])

  useEffect(() => {
    const sc = scroller.current
    const ct = content.current
    if (!sc || !ct) return
    // Past the part it covers: made again around the view (checked as it
    // scrolls; the picture itself moves with the page on its own).
    const scrolled = () => {
      const was = made.current
      if (!was) return soon()
      const c = ct.getBoundingClientRect()
      const s = sc.getBoundingClientRect()
      if (s.top - c.top < was.covers[0] || s.bottom - c.top > was.covers[1]) soon()
    }
    let resized = 0
    const ro = new ResizeObserver(() => {
      window.clearTimeout(resized)
      resized = window.setTimeout(soon, RESIZING)
    })
    ro.observe(sc)
    ro.observe(ct)
    sc.addEventListener('scroll', scrolled, { passive: true })
    return () => {
      ro.disconnect()
      sc.removeEventListener('scroll', scrolled)
      window.clearTimeout(resized)
      window.clearTimeout(timer.current)
      cancelAnimationFrame(frame.current)
      frame.current = 0
    }
  }, [scroller, content, soon])

  return (
    <div className="glass-back" ref={back} aria-hidden>
      <canvas ref={canvas} />
    </div>
  )
}
