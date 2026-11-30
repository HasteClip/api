// Tooltips as the app's: after a moment's rest, on a raised surface, with
// the key that does the same after two spaces ("Back  (Esc)").

import { cloneElement, useEffect, useId, useRef, useState, type ReactElement } from 'react'
import { createPortal } from 'react-dom'

const DELAY = 450

type Spot = { x: number; y: number; below: boolean }

export function Tip({ text, keys, children }: { text: string; keys?: string; children: ReactElement<Record<string, unknown>> }) {
  const id = useId()
  const [spot, setSpot] = useState<Spot | null>(null)
  const timer = useRef<number | undefined>(undefined)
  const el = useRef<HTMLElement | null>(null)

  useEffect(() => () => window.clearTimeout(timer.current), [])

  const show = (target: HTMLElement, now = false) => {
    el.current = target
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(
      () => {
        const r = target.getBoundingClientRect()
        const below = r.top < 48
        setSpot({ x: r.left + r.width / 2, y: below ? r.bottom + 8 : r.top - 8, below })
      },
      now ? 0 : DELAY,
    )
  }
  const hide = () => {
    window.clearTimeout(timer.current)
    setSpot(null)
  }

  const props = children.props as Record<string, (e: unknown) => void>
  const child = cloneElement(children, {
    'aria-describedby': spot ? id : undefined,
    'aria-label': (children.props['aria-label'] as string | undefined) ?? (children.props.children ? undefined : text),
    onPointerEnter: (e: React.PointerEvent<HTMLElement>) => {
      props.onPointerEnter?.(e)
      if (e.pointerType === 'mouse') show(e.currentTarget)
    },
    onPointerLeave: (e: React.PointerEvent<HTMLElement>) => {
      props.onPointerLeave?.(e)
      hide()
    },
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
      props.onPointerDown?.(e)
      hide()
    },
    onFocus: (e: React.FocusEvent<HTMLElement>) => {
      props.onFocus?.(e)
      if (e.currentTarget.matches(':focus-visible')) show(e.currentTarget, true)
    },
    onBlur: (e: React.FocusEvent<HTMLElement>) => {
      props.onBlur?.(e)
      hide()
    },
  })

  return (
    <>
      {child}
      {spot &&
        createPortal(
          <div
            id={id}
            role="tooltip"
            className={spot.below ? 'tip below' : 'tip'}
            style={{ left: Math.min(Math.max(spot.x, 80), window.innerWidth - 80), top: spot.y }}
          >
            {text}
            {keys && <span className="tip-keys">{`  (${keys})`}</span>}
          </div>,
          document.body,
        )}
    </>
  )
}
