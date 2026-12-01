// The signed-in frame, as the app's (`shell.rs`): the rail down the left
// (Clips, Account, and Help at the bottom), the page beside it. On a phone
// the rail is a bar along the bottom instead.

import { FilmSlate, Question, UserCircle } from '@phosphor-icons/react'
import { useEffect, type ReactNode } from 'react'
import { Link, useLocation } from '../router'
import { Tip } from '../ui/Tip'

type Place = 'clips' | 'account'

function placeOf(path: string): Place | null {
  if (path === '/account' || path === '/delete' || path === '/plans') return 'account'
  if (path === '/' || path === '/shared' || path === '/deleted' || path === '/other' || path.startsWith('/games/') || path.startsWith('/collections/'))
    return 'clips'
  return null
}

function RailItem({ href, label, icon, on, external }: { href: string; label: string; icon: ReactNode; on?: boolean; external?: boolean }) {
  const inner = (
    <>
      <span className="rail-pill">{icon}</span>
      <span className="rail-label">{label}</span>
    </>
  )
  return external ? (
    <a className="rail-item" href={href} target="_blank" rel="noreferrer">
      {inner}
    </a>
  ) : (
    <Link className={on ? 'rail-item on' : 'rail-item'} href={href} aria-current={on ? 'page' : undefined}>
      {inner}
    </Link>
  )
}

export function AppShell({ title, children }: { title: string; children: ReactNode }) {
  const { path } = useLocation()
  const place = placeOf(path)
  useEffect(() => {
    document.title = title ? `${title} · HasteClip` : 'HasteClip'
  }, [title])
  return (
    <div className="app">
      <nav className="rail" aria-label="HasteClip">
        <Tip text="Your clips">
          <Link className="rail-glyph" href="/" aria-label="HasteClip">
            <img src="/static/glyph.svg" alt="" width={22} height={22} />
          </Link>
        </Tip>
        <RailItem href="/" label="Clips" icon={<FilmSlate size={20} weight="fill" />} on={place === 'clips'} />
        <RailItem href="/account" label="Account" icon={<UserCircle size={20} weight="fill" />} on={place === 'account'} />
        <div className="rail-end">
          <RailItem href="https://hasteclip.com/help" label="Help" icon={<Question size={20} />} external />
        </div>
      </nav>
      <div className="app-main">{children}</div>
    </div>
  )
}
