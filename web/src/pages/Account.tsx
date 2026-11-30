// The account, as the app's Account and Cloud storage panes: who's signed
// in, the plan, the cloud storage, share links, the computers and browsers
// signed in, the ways to sign in, and deleting it.

import { CloudCheck, Desktop, GlobeSimple, SignOut } from '@phosphor-icons/react'
import { useEffect, useState } from 'react'
import { go, post, said, type Account as AccountT } from '../api'
import { ago, billed, bytes, count, date, dollars, storage as storageText } from '../format'
import { filterPath, isLive } from '../library/model'
import { Link, navigate, useLocation } from '../router'
import { AppShell } from '../shell/AppShell'
import { useStore } from '../store'
import { Button, ButtonLink } from '../ui/Button'
import { useToast } from '../ui/Toast'

/** What the plan card says: its name, its lines, and whether it warns. */
export function planView(a: AccountT, linkDays: number | null, now = new Date()) {
  const p = a.plan
  if (!p) {
    const lines = [
      linkDays
        ? `Recording, clipping, editing, and share links that stay up as long as someone watches them every ${linkDays} days.`
        : 'Recording, clipping, editing, and share links.',
    ]
    if (a.plan_ended_at && linkDays) {
      const end = new Date(new Date(a.plan_ended_at).getTime() + linkDays * 86_400_000)
      if (end > now) lines.push(`Your links from your plan keep working at least until ${date(end)}.`)
    }
    return { name: 'Free', price: null, lines, warn: false }
  }
  const price = p.interval === 'year' ? `${dollars(p.year)} a year` : `${dollars(p.month)} a month`
  const lines = [`${storageText(p.storage)} of cloud storage, and links that never stop working.`]
  if (p.past_due) lines.push('Your last payment didn’t go through. Stripe will try again: check your card under Manage plan.')
  else if (p.period_end && p.cancels) lines.push(`It ends on ${date(p.period_end)}. After that you’re on Free.`)
  else if (p.next) lines.push(`Changes to ${p.next.name}, ${billed(p.next.interval)}, on ${date(p.next.at)}.`)
  else if (p.period_end) lines.push(`Renews on ${date(p.period_end)}.`)
  return { name: p.name, price, lines, warn: p.past_due }
}

/** The button calling off a change that waits: `Keep Pro`, or `Keep yearly`
 *  when only how often it's billed changes. */
export function keepLabel(p: NonNullable<AccountT['plan']>) {
  return p.next?.key === p.key ? `Keep ${billed(p.interval)}` : `Keep ${p.name}`
}

export function Account() {
  const store = useStore()
  const toast = useToast()
  const { query: q } = useLocation()
  const [opening, setOpening] = useState(false)
  const [keeping, setKeeping] = useState(false)
  const a = store.account

  useEffect(() => {
    if (q.has('linked')) {
      toast({ text: 'Linked. You can sign in with it from now on' })
      history.replaceState(history.state, '', '/account')
    }
  }, [q, toast])

  const act = async (what: () => Promise<unknown>, then?: () => void) => {
    try {
      await what()
      then?.()
    } catch (e) {
      toast({ text: said(e), error: true })
    }
  }

  const manage = () =>
    act(async () => {
      setOpening(true)
      try {
        const page = await post<{ url: string }>('/api/billing/manage')
        go(page.url, navigate)
      } finally {
        setOpening(false)
      }
    })

  // Call off the change that waits: the plan goes on as it is.
  const keep = () =>
    act(async () => {
      setKeeping(true)
      try {
        await post('/api/billing/keep')
        await store.reloadAccount()
      } finally {
        setKeeping(false)
      }
    })

  if (!a) return <AppShell title="Account">{null}</AppShell>
  const plan = planView(a, store.config?.link_days ?? 90)
  const s = store.storage
  const live = (store.clips ?? []).filter(isLive)
  const deleted = (store.clips ?? []).filter((c) => c.deleted_at && c.state === 'ready').length
  const share = (store.clips ?? []).filter((c) => c.link).length
  const signOutHere = () =>
    act(
      () => post('/api/sign-out'),
      () => (location.href = '/login'),
    )

  return (
    <AppShell title="Account">
      <div className="page">
        <div className="page-head">
          <h1>Account</h1>
        </div>
        <div className="page-body account">
          <section className="acard who">
            <span className="avatar">{a.email.slice(0, 1).toUpperCase()}</span>
            <div className="who-words">
              <strong>{a.email}</strong>
              <span>Signed in in this browser</span>
            </div>
            <Button kind="ghost" small icon={<SignOut size={15} />} onClick={() => void signOutHere()}>
              Sign out
            </Button>
          </section>

          <h2 className="section-head">Plan</h2>
          <section className="acard">
            <div className="acard-top">
              <span className={plan.warn ? 'plan-name warn' : 'plan-name'}>{plan.name}</span>
              {plan.price && <span className="muted">{plan.price}</span>}
            </div>
            {plan.lines.map((l) => (
              <p key={l} className={plan.warn && l.includes('didn’t') ? 'acard-line warn-text' : 'acard-line'}>
                {l}
              </p>
            ))}
            <div className="acard-buttons">
              {a.plan ? (
                <>
                  {a.plan.next && (
                    <Button kind="primary" onClick={() => void keep()} disabled={keeping}>
                      {keepLabel(a.plan)}
                    </Button>
                  )}
                  {a.manageable && (
                    <Button onClick={() => void manage()} disabled={opening} tip="Your card, receipts or cancelling, on Stripe">
                      Manage plan
                    </Button>
                  )}
                  <Link className="btn ghost" href="/plans">
                    Change plan
                  </Link>
                </>
              ) : (
                <Link className="btn primary" href="/plans">
                  See plans
                </Link>
              )}
            </div>
          </section>

          {s && s.quota > 0 && (
            <>
              <h2 className="section-head">Cloud storage</h2>
              <section className="acard">
                <div className="acard-top">
                  <span className="storage-big tnum">
                    {bytes(s.used)} <span className="muted">of {storageText(s.quota)}</span>
                  </span>
                  <span className="muted tnum">{s.used > 0 && s.used / s.quota < 0.01 ? 'Under 1% used' : `${Math.round((s.used / s.quota) * 100)}% used`}</span>
                </div>
                <span className={s.used / s.quota > 0.9 ? 'meter big warn' : 'meter big'}>
                  <span style={{ width: `${Math.min(100, (s.used / s.quota) * 100)}%` }} />
                </span>
                {s.kept_until && !s.writable ? (
                  <p className="acard-line warn-text">Your plan has ended: your clips are kept until {date(s.kept_until)}. Choose a plan again to keep them.</p>
                ) : (
                  <p className="acard-line">
                    {count(live.length, 'clip')}, on every computer you sign in on.
                    {deleted > 0 && (
                      <>
                        {' '}
                        <Link href={filterPath({ kind: 'deleted' })}>{count(deleted, 'clip')} in Recently deleted</Link> still count.
                      </>
                    )}
                  </p>
                )}
              </section>
            </>
          )}

          <h2 className="section-head">Share links</h2>
          <section className="acard">
            <p className="acard-line">
              {share === 0 ? 'Nothing from your cloud storage is shared.' : `${count(share, 'clip')} from your cloud storage shared with a link.`}{' '}
              {a.plan ? 'They never stop working while you have a plan.' : `Each stops working after ${store.config?.link_days ?? 90} days without a view.`}
            </p>
            {share > 0 && (
              <div className="acard-buttons">
                <Link className="btn ghost" href={filterPath({ kind: 'shared' })}>
                  Show shared clips
                </Link>
              </div>
            )}
          </section>

          <h2 className="section-head">Signed in</h2>
          <section className="acard rows">
            {a.sessions.map((s) => (
              <div key={s.id} className="arow">
                <span className="arow-icon">{s.app ? <Desktop size={18} /> : <GlobeSimple size={18} />}</span>
                <div className="arow-words">
                  <strong>{s.app ? `HasteClip on ${s.name}` : s.name}</strong>
                  <span>{s.current ? 'This browser' : s.last_used ? `Last used ${ago(s.last_used)}` : ''}</span>
                </div>
                <Button
                  kind="ghost"
                  small
                  onClick={() =>
                    void act(
                      () => post(`/api/sessions/${s.id}/sign-out`),
                      () => {
                        if (s.current) location.href = '/login'
                        else {
                          toast({ text: 'Signed out there' })
                          void store.reloadAccount()
                        }
                      },
                    )
                  }
                >
                  Sign out
                </Button>
              </div>
            ))}
          </section>

          <h2 className="section-head">Ways to sign in</h2>
          <section className="acard rows">
            <div className="arow">
              <span className="arow-icon">
                <CloudCheck size={18} />
              </span>
              <div className="arow-words">
                <strong>Email code</strong>
                <span>{a.email}</span>
              </div>
            </div>
            {a.identities.map((i) => (
              <div key={i.key} className="arow">
                <span className="arow-icon">
                  <GlobeSimple size={18} />
                </span>
                <div className="arow-words">
                  <strong>{i.name}</strong>
                  <span>{i.email ?? 'Not linked'}</span>
                </div>
                {i.email ? (
                  <Button kind="ghost" small onClick={() => void act(() => post(`/api/identities/${i.key}/unlink`), () => void store.reloadAccount())}>
                    Unlink
                  </Button>
                ) : (
                  i.can_link && (
                    <ButtonLink kind="ghost" small href={`/oauth/${i.key}?link=1`}>
                      Link {i.name}
                    </ButtonLink>
                  )
                )}
              </div>
            ))}
          </section>

          <div className="account-foot">
            <nav aria-label="About HasteClip">
              <a href="https://hasteclip.com/help">Help</a>
              <a href="https://hasteclip.com/privacy">Privacy</a>
              <a href="https://hasteclip.com/terms">Terms</a>
              <a href="https://status.hasteclip.com">Status</a>
            </nav>
            <Link className="danger-link" href="/delete">
              Delete your account
            </Link>
          </div>
        </div>
      </div>
    </AppShell>
  )
}
