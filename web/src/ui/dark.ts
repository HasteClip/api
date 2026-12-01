import { useEffect, useState } from 'react'

const QUERY = '(prefers-color-scheme: dark)'

/** Whether the page is dark now (it follows the system, as the app does). */
export function useDark() {
  const [dark, setDark] = useState(() => window.matchMedia(QUERY).matches)
  useEffect(() => {
    const m = window.matchMedia(QUERY)
    const on = () => setDark(m.matches)
    m.addEventListener('change', on)
    return () => m.removeEventListener('change', on)
  }, [])
  return dark
}

let probe: CanvasRenderingContext2D | null = null

/** A colour of the page's palette (`--raise`, `--stage`) as 0–255 RGB,
 *  however it's written (the built CSS shortens `#ffffff` to `#fff`): the
 *  browser reads it, as a canvas's fill. */
export function paletteRgb(name: string): [number, number, number] {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  probe ??= document.createElement('canvas').getContext('2d')
  if (!probe || !v) return [0, 0, 0]
  probe.fillStyle = '#000'
  probe.fillStyle = v
  const read = String(probe.fillStyle)
  const hex = /^#([0-9a-f]{6})$/i.exec(read)
  if (hex) {
    const n = parseInt(hex[1], 16)
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255]
  }
  const rgb = /^rgba?\((\d+)[ ,]+(\d+)[ ,]+(\d+)/.exec(read)
  return rgb ? [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])] : [0, 0, 0]
}
