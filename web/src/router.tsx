// A small router: the address is the state. `useLocation` re-renders on
// navigation, `navigate` and `Link` move without loading the page again,
// and every place (a filter, a search, a clip) has an address of its own,
// so Back goes where it should.

import { useEffect, useLayoutEffect, useState, type AnchorHTMLAttributes, type MouseEvent, type RefObject } from 'react'

const MOVED = 'hasteclip:moved'

/** Each history entry's own key, for remembering where it was scrolled to. */
function entryKey(): string {
  const s = history.state as { k?: string } | null
  return s?.k ?? 'start'
}

let popped = false

export function navigate(to: string, { replace = false } = {}) {
  if (to === location.pathname + location.search) return
  const state = { k: Math.random().toString(36).slice(2) }
  if (replace) history.replaceState({ k: entryKey() }, '', to)
  else history.pushState(state, '', to)
  popped = false
  window.dispatchEvent(new Event(MOVED))
}

export type Loc = { path: string; query: URLSearchParams; key: string }

const read = (): Loc => ({ path: location.pathname, query: new URLSearchParams(location.search), key: entryKey() })

/** The current address (path and query), kept up to date. */
export function useLocation(): Loc {
  const [loc, setLoc] = useState(read)
  useEffect(() => {
    const moved = () => setLoc(read())
    const back = () => {
      popped = true
      moved()
    }
    window.addEventListener('popstate', back)
    window.addEventListener(MOVED, moved)
    return () => {
      window.removeEventListener('popstate', back)
      window.removeEventListener(MOVED, moved)
    }
  }, [])
  return loc
}

const scrolled = new Map<string, number>()

/** Remember how far `el` is scrolled for each history entry: coming back
 *  (Back, Forward) puts it there again; anywhere new starts at the top. */
export function useScrollMemory(el: RefObject<HTMLElement | null>, key: string, ready = true) {
  useLayoutEffect(() => {
    const node = el.current
    if (!node || !ready) return
    node.scrollTop = popped ? (scrolled.get(key) ?? 0) : 0
    const keep = () => scrolled.set(key, node.scrollTop)
    node.addEventListener('scroll', keep, { passive: true })
    return () => node.removeEventListener('scroll', keep)
  }, [el, key, ready])
}

/** A link within the web app (others are plain `<a>`s). */
export function Link({ href, onClick, replace, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; replace?: boolean }) {
  const go = (e: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(e)
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    e.preventDefault()
    navigate(href, { replace })
  }
  return <a href={href} onClick={go} {...rest} />
}

/** `?a=1&b=2` (or nothing), the empty values left out. */
export function query(pairs: Record<string, string | null | undefined>) {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(pairs)) if (v) q.set(k, v)
  const s = q.toString()
  return s ? `?${s}` : ''
}

/** A path with one part after a prefix (`/clips/<id>`): the part, decoded. */
export function after(path: string, prefix: string): string | null {
  if (!path.startsWith(prefix)) return null
  const rest = path.slice(prefix.length)
  if (!rest || rest.includes('/')) return null
  try {
    return decodeURIComponent(rest)
  } catch {
    return null
  }
}
