// Dragging clips, as the app does it (`library_view.rs`: `follow_drag`,
// `finish_drag`): once the pointer has moved a few pixels with the button
// down, the clips go with it: a small picture of the one picked up (a stack
// and how many, when there are several), and once it's over a place that
// takes them, what letting go does there ("Move to Counter-Strike 2", "Add to
// Demo"). Esc puts them back. The app draws its own picture rather than the
// system's, and so does this: the browser's would be the whole thumbnail.

import type { PointerEvent as ReactPointerEvent } from 'react'
import type { CloudClip } from '../api'

/** Where clips can go: the panel's rows say which with `data-drop`. */
export type DropOn = { kind: 'folder'; name: string } | { kind: 'other' } | { kind: 'collection'; id: string } | { kind: 'new' }

/** A place's `data-drop` value. */
export function dropKey(on: DropOn): string {
  switch (on.kind) {
    case 'folder':
      return `folder:${on.name}`
    case 'collection':
      return `collection:${on.id}`
    default:
      return on.kind
  }
}

export function parseDrop(key: string): DropOn | null {
  if (key === 'other' || key === 'new') return { kind: key }
  const at = key.indexOf(':')
  const kind = key.slice(0, at)
  const rest = key.slice(at + 1)
  if (at > 0 && kind === 'folder') return { kind: 'folder', name: rest }
  if (at > 0 && kind === 'collection') return { kind: 'collection', id: rest }
  return null
}

export type Dragging = {
  ids: string[]
  /** The clip picked up: its picture is the one shown. */
  clip: CloudClip
  /** The pointer, in the window. */
  x: number
  y: number
  /** In the window: outside it nothing is drawn and nothing takes them. */
  inside: boolean
  /** What's under the pointer, if it takes them: its `data-drop`, and what
   *  letting go there does. */
  target: { key: string; label: string } | null
}

export type DropRules = {
  /** What letting go of `ids` on `on` does ("Move to …"), or null where
   *  they can't go (they're all there already). */
  label: (ids: string[], on: DropOn) => string | null
  drop: (ids: string[], on: DropOn) => void
}

let now: Dragging | null = null
let rules: DropRules = { label: () => null, drop: () => {} }
const listeners = new Set<() => void>()

/** What a drop does, and where one can go: the library's, set as it renders. */
export function setDropRules(r: DropRules) {
  rules = r
}

export function subscribeDrag(l: () => void) {
  listeners.add(l)
  return () => {
    listeners.delete(l)
  }
}

export const dragNow = () => now
/** The place under the pointer that takes the clips, if any (its key). */
export const dropTargetNow = () => now?.target?.key ?? null

function set(next: Dragging | null) {
  now = next
  for (const l of listeners) l()
}

/** How far the pointer moves, held down, before it's a drag (egui's). */
const THRESHOLD = 6

/** A pointer went down on a clip's picture. If it moves far enough before
 *  it comes up, the clips (`ids()`, asked then) go with it; if not, it was a
 *  click, left to the card. */
export function pressOnClip(e: ReactPointerEvent, clip: CloudClip, ids: () => string[]) {
  if (e.button !== 0 || e.pointerType === 'touch' || now) return
  const pointer = e.pointerId
  const start = { x: e.clientX, y: e.clientY }
  let last = start
  let dragging = false
  const root = document.documentElement

  // What's under the pointer, and whether it takes the clips.
  const look = () => {
    const s = now
    if (!s) return
    const { x, y } = last
    const inside = x >= 0 && y >= 0 && x < window.innerWidth && y < window.innerHeight
    let target: Dragging['target'] = null
    if (inside) {
      const key = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-drop]')?.dataset.drop
      const on = key ? parseDrop(key) : null
      const label = on ? rules.label(s.ids, on) : null
      if (key && label) target = { key, label }
    }
    root.classList.toggle('drop-ok', target !== null)
    set({ ...s, x, y, inside, target })
  }

  const move = (ev: PointerEvent) => {
    if (ev.pointerId !== pointer) return
    last = { x: ev.clientX, y: ev.clientY }
    if (!dragging) {
      if (Math.hypot(last.x - start.x, last.y - start.y) < THRESHOLD) return
      dragging = true
      root.classList.add('dragging-clips')
      window.getSelection()?.removeAllRanges()
      set({ ids: ids(), clip, x: last.x, y: last.y, inside: true, target: null })
    }
    look()
  }
  const finish = (drop: boolean) => {
    window.removeEventListener('pointermove', move, true)
    window.removeEventListener('pointerup', up, true)
    window.removeEventListener('pointercancel', cancel, true)
    window.removeEventListener('keydown', key, true)
    window.removeEventListener('blur', cancel)
    window.removeEventListener('scroll', look, true)
    if (!dragging) return
    const s = now
    root.classList.remove('dragging-clips', 'drop-ok')
    set(null)
    // The click that comes with letting go isn't one: it would open the
    // clip it was let go on.
    const swallow = (ev: MouseEvent) => {
      ev.stopPropagation()
      ev.preventDefault()
    }
    window.addEventListener('click', swallow, true)
    window.setTimeout(() => window.removeEventListener('click', swallow, true), 0)
    const on = drop && s?.target ? parseDrop(s.target.key) : null
    if (s && on) rules.drop(s.ids, on)
  }
  const up = (ev: PointerEvent) => {
    if (ev.pointerId === pointer) finish(true)
  }
  const cancel = () => finish(false)
  const key = (ev: KeyboardEvent) => {
    if (ev.key !== 'Escape' || !dragging) return
    // Only the drag: not the selection too, as Esc otherwise does.
    ev.stopPropagation()
    ev.preventDefault()
    finish(false)
  }
  window.addEventListener('pointermove', move, true)
  window.addEventListener('pointerup', up, true)
  window.addEventListener('pointercancel', cancel, true)
  window.addEventListener('keydown', key, true)
  window.addEventListener('blur', cancel)
  // Scrolling moves what's under a pointer that stays still.
  window.addEventListener('scroll', look, { capture: true, passive: true })
}
