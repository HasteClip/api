// Menus as the app's (`ui_kit.rs`): a raised card of 30 px rows, with icons,
// key hints on the right, ticks, submenus (›), headings and lines between
// groups. Opened at a point (a right-click) or under a button; arrows,
// Enter and Esc work; a click anywhere else closes it.

import { CaretRight, Check } from '@phosphor-icons/react'
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

export type MenuItem =
  | {
      label: string
      icon?: ReactNode
      keys?: string
      /** A word on the right, dimmed, as key hints are ("Original"). */
      hint?: string
      danger?: boolean
      disabled?: boolean
      checked?: boolean
      onSelect?: () => void
      items?: MenuEntry[]
    }
  | { heading: string }
  | { note: string }

export type MenuEntry = MenuItem | 'sep' | null | false | undefined

/** Where a menu opens: its top left, or (`right`) its top right; where to
 *  go instead if it would run off the right (`flipX`, a submenu's). */
export type MenuSpot = { x: number; y: number; right?: boolean; flipX?: number }

type Row = Extract<MenuItem, { label: string }>

const isRow = (e: MenuEntry): e is Row => !!e && e !== 'sep' && 'label' in e

/** Where to open a menu under a button. */
export function spotUnder(el: HTMLElement, alignRight = false): MenuSpot {
  const r = el.getBoundingClientRect()
  return { x: alignRight ? r.right : r.left, y: r.bottom + 4, right: alignRight }
}

type Props = { at: MenuSpot; entries: MenuEntry[]; onClose: () => void; onDone?: () => void; sub?: boolean }

export function Menu({ at, entries, onClose, onDone, sub }: Props) {
  const list = entries.filter(Boolean) as (MenuItem | 'sep')[]
  const done = onDone ?? onClose
  const card = useRef<HTMLDivElement>(null)
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null)
  const [active, setActive] = useState(-1)
  const [open, setOpen] = useState<{ i: number; at: MenuSpot } | null>(null)

  // Kept on screen: flipped left, or moved up, where it would run off.
  useLayoutEffect(() => {
    const el = card.current
    if (!el) return
    const w = el.offsetWidth
    const h = el.offsetHeight
    let left = at.right ? at.x - w : at.x
    if (left + w > window.innerWidth - 8) left = at.flipX !== undefined ? at.flipX - w : window.innerWidth - w - 8
    let top = at.y
    if (top + h > window.innerHeight - 8) top = Math.max(8, window.innerHeight - h - 8)
    setPos({ left: Math.max(8, left), top })
  }, [at])

  useEffect(() => {
    if (sub) return
    const away = (e: PointerEvent) => {
      if (!(e.target as HTMLElement).closest('.menu')) onClose()
    }
    const keys = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onClose()
      }
    }
    const away2 = () => onClose()
    window.addEventListener('pointerdown', away, true)
    window.addEventListener('keydown', keys, true)
    window.addEventListener('blur', away2)
    window.addEventListener('resize', away2)
    return () => {
      window.removeEventListener('pointerdown', away, true)
      window.removeEventListener('keydown', keys, true)
      window.removeEventListener('blur', away2)
      window.removeEventListener('resize', away2)
    }
  }, [onClose, sub])

  useEffect(() => {
    card.current?.focus({ preventScroll: true })
  }, [])

  const rows = list.map((e, i) => ({ e, i })).filter(({ e }) => isRow(e) && !e.disabled)

  const choose = (i: number, row?: HTMLElement | null) => {
    const e = list[i]
    if (!isRow(e) || e.disabled) return
    if (e.items) {
      const r = (row ?? card.current?.querySelector<HTMLElement>(`[data-i="${i}"]`))?.getBoundingClientRect()
      if (r) setOpen({ i, at: { x: r.right + 2, y: r.top - 4, flipX: r.left - 2 } })
      return
    }
    done()
    e.onSelect?.()
  }

  const onKey = (ev: React.KeyboardEvent) => {
    ev.stopPropagation()
    const at = rows.findIndex(({ i }) => i === active)
    if (ev.key === 'ArrowDown' || ev.key === 'ArrowUp') {
      ev.preventDefault()
      const next = ev.key === 'ArrowDown' ? (at + 1) % rows.length : (at - 1 + rows.length) % rows.length
      setActive(rows[next]?.i ?? -1)
      setOpen(null)
    } else if (ev.key === 'Enter' || ev.key === ' ' || ev.key === 'ArrowRight') {
      if (active < 0) return
      const e = list[active]
      if (ev.key === 'ArrowRight' && !(isRow(e) && e.items)) return
      ev.preventDefault()
      choose(active)
    } else if (ev.key === 'ArrowLeft' && sub) {
      ev.preventDefault()
      onClose()
    } else if (ev.key === 'Escape' && sub) {
      ev.preventDefault()
      onClose()
    }
  }

  const submenu = open && isRow(list[open.i]) ? (list[open.i] as Row) : null

  const node = (
    <div
      ref={card}
      className="menu"
      role="menu"
      tabIndex={-1}
      style={pos ? { left: pos.left, top: pos.top } : { left: at.x, top: at.y, visibility: 'hidden' }}
      onKeyDown={onKey}
      onContextMenu={(e) => e.preventDefault()}
    >
      {list.map((e, i) => {
        if (e === 'sep') return <div key={i} className="menu-sep" role="separator" />
        if ('heading' in e)
          return (
            <div key={i} className="menu-heading">
              {e.heading}
            </div>
          )
        if ('note' in e)
          return (
            <div key={i} className="menu-note">
              {e.note}
            </div>
          )
        const cls = ['menu-row', e.danger && 'danger', i === active && 'active'].filter(Boolean).join(' ')
        return (
          <button
            key={i}
            data-i={i}
            type="button"
            role={e.checked !== undefined ? 'menuitemcheckbox' : 'menuitem'}
            aria-checked={e.checked}
            aria-haspopup={e.items ? 'menu' : undefined}
            disabled={e.disabled}
            className={cls}
            onPointerEnter={(ev) => {
              if (e.disabled) return
              setActive(i)
              if (e.items) choose(i, ev.currentTarget)
              else setOpen(null)
            }}
            onClick={(ev) => choose(i, ev.currentTarget)}
          >
            <span className="menu-icon">{e.checked ? <Check size={15} weight="bold" /> : e.icon}</span>
            <span className="menu-label">{e.label}</span>
            {(e.hint ?? e.keys) && <span className="menu-keys">{e.hint ?? e.keys}</span>}
            {e.items && <CaretRight className="menu-more" size={12} weight="bold" />}
          </button>
        )
      })}
      {submenu?.items && open && (
        <Menu at={open.at} entries={submenu.items} sub onClose={() => setOpen(null)} onDone={done} />
      )}
    </div>
  )
  return sub ? node : createPortal(node, document.body)
}

/** A menu's state: where it's open, if it is. */
export function useMenu() {
  const [at, setAt] = useState<MenuSpot | null>(null)
  return { at, open: setAt, close: () => setAt(null) }
}
