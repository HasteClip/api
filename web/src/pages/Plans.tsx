// The plans: Free, Plus and Pro side by side, monthly or yearly, as the
// app's Plans dialog. Choosing one goes to Stripe's Checkout; someone with
// a plan changes it on Stripe's page. Signed in, it's in the app's frame.

import { Check } from '@phosphor-icons/react'
import { useEffect, useState, type ReactNode } from 'react'
import { getAccount, getConfig, go, post, said, type Account, type Config } from '../api'
import { dollars, perMonth, storage } from '../format'
import { Link, navigate, query, useLocation } from '../router'
import { AppShell } from '../shell/AppShell'
import { PublicShell } from '../shell/PublicShell'
import { Button } from '../ui/Button'

const LINES = ['Links that never stop working', 'Links in original quality', 'Free up space on your computer']

export function Plans({ inApp = false }: { inApp?: boolean }) {
  const { query: q } = useLocation()
  const [config, setConfig] = useState<Config | null>(null)
  const [account, setAccount] = useState<Account | null | undefined>(undefined)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    Promise.all([getConfig(), getAccount()]).then(
      ([c, a]) => {
        setConfig(c)
        setAccount(a)
      },
      (e) => setError(said(e)),
    )
  }, [])

  const frame = (children: ReactNode) =>
    inApp ? (
      <AppShell title="Plans">
        <div className="page">
          <div className="page-head">
            <Link className="btn ghost small" href="/account">
              Account
            </Link>
          </div>
          {children}
        </div>
      </AppShell>
    ) : (
      <PublicShell
        title="Plans"
        right={
          <Link className="btn ghost" href={`/login${query({ next: '/plans' })}`}>
            Sign in
          </Link>
        }
      >
        {children}
      </PublicShell>
    )

  if (!config || account === undefined) return frame(error ? <p className="error">{error}</p> : null)

  const asked = q.get('interval')
  const yearly = asked ? asked === 'year' : account?.plan?.interval === 'year'
  const interval = yearly ? 'year' : 'month'
  const current = account?.plan?.key ?? null
  const setYearly = (y: boolean) => navigate(`/plans${query({ interval: y ? 'year' : 'month' })}`, { replace: true })

  const choose = async (key: string) => {
    setError('')
    if (!account) return navigate(`/login${query({ next: `/plans?interval=${interval}` })}`)
    setBusy(true)
    try {
      const page = current ? await post<{ url: string }>('/api/billing/manage') : await post<{ url: string }>('/api/billing/checkout', { plan: key, interval })
      go(page.url, navigate)
    } catch (e) {
      setError(said(e))
      setBusy(false)
    }
  }

  return frame(
      <div className="plans">
        <h1>Plans</h1>
        <p className="lead">Everything in HasteClip is free. Plans add cloud storage for your clips, and share links that never stop working.</p>
        <div className="seg" role="radiogroup" aria-label="Billing">
          <button type="button" role="radio" aria-checked={!yearly} onClick={() => setYearly(false)}>
            Monthly
          </button>
          <button type="button" role="radio" aria-checked={yearly} onClick={() => setYearly(true)}>
            Yearly (save {config.yearly_saving}%)
          </button>
        </div>
        {error && <p className="error">{error}</p>}
        {!config.buyable && <p className="muted">Plans can’t be bought yet.</p>}
        <div className="plan-cards">
          <article className="plan-card">
            <h2>
              Free{account && !current && <span className="yours">Your plan</span>}
            </h2>
            <p className="price">$0</p>
            <p className="note">No account needed.</p>
            <ul>
              <li>
                <Check size={13} weight="bold" /> Recording, clipping and editing
              </li>
              <li>
                <Check size={13} weight="bold" /> Share links up to 100 MB each
              </li>
              <li>
                <Check size={13} weight="bold" /> Links stay up while they’re watched
              </li>
            </ul>
          </article>
          {config.plans.map((p, i) => {
            const theirs = current === p.key
            const label = theirs ? 'Manage plan' : current ? `Switch to ${p.name}` : `Choose ${p.name}`
            return (
              <article key={p.key} className={i === config.plans.length - 1 ? 'plan-card featured' : 'plan-card'}>
                <h2>
                  {p.name}
                  {theirs && <span className="yours">Your plan</span>}
                </h2>
                <p className="price">
                  {dollars(yearly ? p.year : p.month)}
                  <span> a {interval}</span>
                </p>
                <p className="note">{yearly ? `${perMonth(p.year)} a month, billed yearly` : 'Billed monthly. Cancel any time.'}</p>
                <ul>
                  {[`${storage(p.storage)} of cloud storage`, ...LINES].map((l) => (
                    <li key={l}>
                      <Check size={13} weight="bold" /> {l}
                    </li>
                  ))}
                </ul>
                <Button kind={current ? 'normal' : 'primary'} wide onClick={() => void choose(p.key)} disabled={busy || !config.buyable}>
                  {label}
                </Button>
              </article>
            )
          })}
        </div>
        <p className="muted fine">Prices in US dollars, VAT included. Stripe handles the payment, and you can cancel any time.</p>
      </div>,
  )
}
