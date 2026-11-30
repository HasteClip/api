// The account: its plan, the computers and browsers signed in, the ways to
// sign in, and deleting it.

import { useCallback, useEffect, useState } from 'react'
import { getAccount, go, post, type Account } from '../api'
import { ago, billed, date, dollars, storage } from '../format'
import { Link, navigate, useLocation } from '../router'
import { ErrorText, Loading, Nav, Page } from '../ui'

/** What the plan panel says: its name, its lines, and whether it warns. */
export function planView(a: Account, now = new Date()) {
  const p = a.plan
  if (!p) {
    const lines = ['Share links stay up as long as someone watches them every 90 days.']
    if (a.plan_ended_at) {
      const end = new Date(new Date(a.plan_ended_at).getTime() + 90 * 86_400_000)
      if (end > now) lines.push(`Your links from your plan keep working at least until ${date(end)}.`)
    }
    return { name: 'Free', lines, warn: false }
  }
  const price = p.interval === 'year' ? `${dollars(p.year)} a year` : `${dollars(p.month)} a month`
  const lines = [`${storage(p.storage)} of cloud storage, and links that never stop working. ${price}.`]
  if (p.past_due) lines.push('Your last payment didn’t go through. Stripe will try again: check your card under Manage plan.')
  else if (p.period_end && p.cancels)
    lines.push(`It ends on ${date(p.period_end)}. After that you’re on Free, and your links get 90 days from then.`)
  else if (p.next) lines.push(`Changes to ${p.next.name}, ${billed(p.next.interval)}, on ${date(p.next.at)}.`)
  else if (p.period_end) lines.push(`Renews on ${date(p.period_end)}.`)
  return { name: p.name, lines, warn: p.past_due }
}

/** The button calling off a change that waits: `Keep Pro`, or `Keep yearly`
 *  when only how often it's billed changes. */
export function keepLabel(p: NonNullable<Account['plan']>) {
  return p.next?.key === p.key ? `Keep ${billed(p.interval)}` : `Keep ${p.name}`
}

export function Home() {
  const { query: q } = useLocation()
  const [account, setAccount] = useState<Account | null>(null)
  const [note, setNote] = useState(q.has('linked') ? 'Linked. You can sign in with it from now on.' : '')
  const [error, setError] = useState('')
  const [opening, setOpening] = useState(false)
  const [keeping, setKeeping] = useState(false)

  const load = useCallback(async () => {
    try {
      const a = await getAccount()
      if (!a) return navigate('/login', { replace: true })
      setAccount(a)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }, [])

  useEffect(() => {
    void load()
    // Said once: the address goes back to plain.
    if (q.has('linked')) history.replaceState(null, '', '/account')
  }, [load, q])

  const act = async (what: () => Promise<unknown>, then?: () => void) => {
    setError('')
    try {
      await what()
      then?.()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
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
        await load()
      } finally {
        setKeeping(false)
      }
    })

  if (!account) return error ? <Page title="Your account"><ErrorText>{error}</ErrorText></Page> : <Loading />
  const plan = planView(account)
  return (
    <Page title="Your account" bar={<Nav />}>
      <div className="account">
        <h1>Your account</h1>
        <p className="lead">{account.email}</p>
        {note && (
          <p className="ok" role="status">
            {note}
          </p>
        )}
        <ErrorText>{error}</ErrorText>

        <section className="panel">
          <div className="panel-head">
            <h2>Plan</h2>
            <span className={plan.warn ? 'badge warn' : 'badge'}>{plan.name}</span>
          </div>
          {plan.lines.map((l) => (
            <p key={l}>{l}</p>
          ))}
          <div className="row-actions">
            {account.plan ? (
              <Link className="button quiet" href="/plans">
                Change plan
              </Link>
            ) : (
              <Link className="button" href="/plans">
                See plans
              </Link>
            )}
            {account.plan?.next && (
              <button className="button quiet" type="button" onClick={keep} disabled={keeping}>
                {keepLabel(account.plan)}
              </button>
            )}
            {account.manageable && (
              <button
                className="button quiet"
                type="button"
                onClick={manage}
                disabled={opening}
                title="Your card, receipts or cancelling, on Stripe"
              >
                Manage plan
              </button>
            )}
          </div>
        </section>

        <section className="panel">
          <h2>Signed in</h2>
          <ul className="rows">
            {account.sessions.map((s) => (
              <li key={s.id}>
                <div>
                  <strong>{s.app ? `HasteClip on ${s.name}` : s.name}</strong>
                  <span>{s.current ? 'This browser' : s.last_used ? `Last used ${ago(s.last_used)}` : ''}</span>
                </div>
                <button
                  className="button quiet small"
                  type="button"
                  onClick={() =>
                    act(
                      () => post(`/api/sessions/${s.id}/sign-out`),
                      () => {
                        if (s.current) return navigate('/login')
                        setNote('Signed out there.')
                        void load()
                      },
                    )
                  }
                >
                  Sign out
                </button>
              </li>
            ))}
          </ul>
        </section>

        <section className="panel">
          <h2>Ways to sign in</h2>
          <ul className="rows">
            <li>
              <div>
                <strong>Email code</strong>
                <span>{account.email}</span>
              </div>
            </li>
            {account.identities.map((i) => (
              <li key={i.key}>
                <div>
                  <strong>{i.name}</strong>
                  <span>{i.email ?? 'Not linked'}</span>
                </div>
                {i.email ? (
                  <button
                    className="button quiet small"
                    type="button"
                    onClick={() => act(() => post(`/api/identities/${i.key}/unlink`), () => void load())}
                  >
                    Unlink
                  </button>
                ) : (
                  i.can_link && (
                    <a className="button quiet small" href={`/oauth/${i.key}?link=1`}>
                      Link {i.name}
                    </a>
                  )
                )}
              </li>
            ))}
          </ul>
        </section>

        <p className="fine danger-zone">
          <Link href="/delete">Delete your account</Link>
        </p>
      </div>
    </Page>
  )
}
