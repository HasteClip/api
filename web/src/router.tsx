// A small router: the web app has a handful of pages, which isn't worth a
// library. The address is the state: `usePath` re-renders on navigation, and
// `navigate` and `Link` move without loading the page again.

import { useEffect, useState, type AnchorHTMLAttributes, type MouseEvent } from 'react'

const MOVED = 'hasteclip:moved'

export function navigate(to: string, { replace = false } = {}) {
  if (replace) history.replaceState(null, '', to)
  else history.pushState(null, '', to)
  window.dispatchEvent(new Event(MOVED))
  window.scrollTo(0, 0)
}

/** The current address (path and query), kept up to date. */
export function useLocation() {
  const read = () => ({ path: location.pathname, query: new URLSearchParams(location.search) })
  const [loc, setLoc] = useState(read)
  useEffect(() => {
    const moved = () => setLoc(read())
    window.addEventListener('popstate', moved)
    window.addEventListener(MOVED, moved)
    return () => {
      window.removeEventListener('popstate', moved)
      window.removeEventListener(MOVED, moved)
    }
  }, [])
  return loc
}

/** A link within the web app (others are plain `<a>`s). */
export function Link({ href, onClick, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string }) {
  const go = (e: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(e)
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    e.preventDefault()
    navigate(href)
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
