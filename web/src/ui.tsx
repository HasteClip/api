// The frame every page has (the bar, the footer), and pieces pages share.

import { useEffect, type ReactNode } from 'react'
import { Link, useLocation } from './router'

/** The signed-in places: the clips, and the account. */
export function Nav() {
  const { path } = useLocation()
  const clips = path === '/' || path.startsWith('/clips/') || path === '/deleted'
  return (
    <nav className="nav" aria-label="HasteClip">
      <Link href="/" aria-current={clips ? 'page' : undefined}>
        Clips
      </Link>
      <Link href="/account" aria-current={path === '/account' ? 'page' : undefined}>
        Account
      </Link>
    </nav>
  )
}

export function Page({ title, bar, children }: { title: string; bar?: ReactNode; children: ReactNode }) {
  useEffect(() => {
    document.title = `${title} · HasteClip`
  }, [title])
  return (
    <>
      <header className="bar">
        <a className="brand" href="https://hasteclip.com">
          <img src="/static/glyph.svg" alt="" />
          HasteClip
        </a>
        {bar}
      </header>
      <main>{children}</main>
      <footer>
        <span>
          <a href="https://hasteclip.com">HasteClip</a>, a fast, free clip recorder for Windows, macOS and Linux.
        </span>
        <a href="https://status.hasteclip.com">Status</a>
      </footer>
    </>
  )
}

/** A page that only says something, with a button on if there's one. */
export function Notice({ title, text, button }: { title: string; text: string; button?: { label: string; href: string } }) {
  return (
    <Page title={title}>
      <div className="notice">
        <h1>{title}</h1>
        <p>{text}</p>
        {button &&
          (button.href.startsWith('/') ? (
            <Link className="button" href={button.href}>
              {button.label}
            </Link>
          ) : (
            <a className="button" href={button.href}>
              {button.label}
            </a>
          ))}
      </div>
    </Page>
  )
}

/** While a page's data is on its way: nothing yet (it's quick). */
export function Loading() {
  return <Page title="HasteClip">{null}</Page>
}

export function ErrorText({ children }: { children: ReactNode }) {
  return children ? (
    <p className="error" role="alert">
      {children}
    </p>
  ) : null
}
