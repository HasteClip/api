// The frame of the pages anyone sees (signing in, Plans, Thanks, a page
// that isn't there): the marketing site's header and footer, so going from
// hasteclip.com to here and back feels like one site.

import { useEffect, type ReactNode } from 'react'
import { Link } from '../router'

const SITE = 'https://hasteclip.com'
const GITHUB = 'https://github.com/hasteclip/hasteclip'

const FOOTER: { title: string; links: [string, string][] }[] = [
  {
    title: 'Product',
    links: [
      ['Download', `${SITE}/download`],
      ['Plans', '/plans'],
      ['Help', `${SITE}/help`],
      ['Changelog', `${SITE}/changelog`],
    ],
  },
  {
    title: 'Project',
    links: [
      ['Source code', GITHUB],
      ['Report a bug', `${GITHUB}/issues`],
      ['Support the project', 'https://ko-fi.com/kaillr'],
    ],
  },
  {
    title: 'About',
    links: [
      ['Privacy', `${SITE}/privacy`],
      ['Terms', `${SITE}/terms`],
      ['Status', 'https://status.hasteclip.com'],
      ['Report a security issue', `${GITHUB}/security/advisories/new`],
    ],
  },
]

export function PublicShell({ title, right, children }: { title: string; right?: ReactNode; children: ReactNode }) {
  useEffect(() => {
    document.title = `${title} · HasteClip`
  }, [title])
  return (
    <div className="public">
      <header className="site-bar">
        <div className="site-bar-in">
          <a className="site-brand" href={SITE}>
            <img src="/static/glyph.svg" alt="" width={24} height={24} />
            HasteClip
          </a>
          <nav className="site-nav" aria-label="HasteClip">
            <a href={`${SITE}/#features`}>Features</a>
            <a href={`${SITE}/download`}>Download</a>
            <a href={`${SITE}/help`}>Help</a>
          </nav>
          <div className="site-right">{right}</div>
        </div>
      </header>
      <main className="public-main">{children}</main>
      <footer className="site-foot">
        <div className="site-foot-in">
          <div className="site-foot-brand">
            <img src="/static/glyph.svg" alt="" width={28} height={28} />
            <p>A fast, free clip recorder and editor for Mac, Windows and Linux. No ads.</p>
          </div>
          {FOOTER.map((g) => (
            <div key={g.title} className="site-foot-group">
              <h2>{g.title}</h2>
              <ul>
                {g.links.map(([label, href]) => (
                  <li key={label}>{href.startsWith('/') ? <Link href={href}>{label}</Link> : <a href={href}>{label}</a>}</li>
                ))}
              </ul>
            </div>
          ))}
        </div>
        <p className="site-foot-line">© {new Date().getFullYear()} HasteClip. Free and open source (GPL-3.0), written in Rust.</p>
      </footer>
    </div>
  )
}

/** A page that only says something, with a button on if there's one. */
export function Notice({
  title,
  text,
  button,
  right,
}: {
  title: string
  text: string
  button?: { label: string; href: string }
  right?: ReactNode
}) {
  return (
    <PublicShell title={title} right={right}>
      <section className="notice">
        <img src="/static/glyph.svg" alt="" width={36} height={36} />
        <h1>{title}</h1>
        <p>{text}</p>
        {button &&
          (button.href.startsWith('/') ? (
            <Link className="btn primary" href={button.href}>
              {button.label}
            </Link>
          ) : (
            <a className="btn primary" href={button.href}>
              {button.label}
            </a>
          ))}
      </section>
    </PublicShell>
  )
}
