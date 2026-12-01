// The plans: Free, Plus and Pro side by side, monthly or yearly, as the
// app's Plans dialog. A first plan is bought on Stripe's Checkout. Someone
// with a plan switches (another plan, or monthly to yearly and back) on
// Stripe's page confirming that change, which shows what's due; a move down
// waits for the end of what's paid for, and until then it can be called off
// (Keep), but nothing else chosen. Signed in, it's in the app's frame.

import { Check } from '@phosphor-icons/react'
import { useEffect, useState, type ReactNode } from 'react'
import { getAccount, getConfig, go, post, said, type Account, type Config } from '../api'
import { billed, date, dollars, perMonth, storage } from '../format'
import { Link, navigate, query, useLocation } from '../router'
import { AppShell } from '../shell/AppShell'
import { PublicShell } from '../shell/PublicShell'
import { Button } from '../ui/Button'
import { keepLabel } from './Account'

const LINES = ['Links that never stop working', 'Links of any size, in original quality', 'Free up space on your computer']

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
  const current = account?.plan ?? null
  const next = current?.next ?? null
  const setYearly = (y: boolean) => navigate(`/plans${query({ interval: y ? 'year' : 'month' })}`, { replace: true })

  const run = async (what: () => Promise<void>) => {
    setError('')
    setBusy(true)
    try {
      await what()
    } catch (e) {
      setError(said(e))
      setBusy(false)
    }
  }
  // Checkout for a first plan, Stripe's confirming page for a change.
  const choose = (key: string) => {
    if (!account) return navigate(`/login${query({ next: `/plans?interval=${interval}` })}`)
    return run(async () => {
      const page = current
        ? await post<{ url: string }>('/api/billing/switch', { plan: key, interval })
        : await post<{ url: string }>('/api/billing/checkout', { plan: key, interval })
      go(page.url, navigate)
    })
  }
  const manage = () =>
    run(async () => {
      const page = await post<{ url: string }>('/api/billing/manage')
      go(page.url, navigate)
    })
  const keep = () =>
    run(async () => {
      await post('/api/billing/keep')
      setAccount(await getAccount())
      setBusy(false)
    })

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
      {current && next && (
        <p className="plans-note">
          Your plan changes to {next.name}, {billed(next.interval)}, on {date(next.at)}. To choose another, keep your plan first.
        </p>
      )}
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
              <Check size={13} weight="bold" /> Links stop after {config.link_days ?? 90} days without a view
            </li>
          </ul>
        </article>
        {config.plans.map((p, i) => {
          const theirs = current?.key === p.key && current.interval === interval
          const coming = next?.key === p.key && next.interval === interval
          // Its button: choosing it, switching to it, keeping it (a change
          // waits), or the plan as it is. The change that waits has none.
          let button: { label: string; act: () => void; primary: boolean; off?: boolean } | null
          if (!current) button = { label: `Choose ${p.name}`, act: () => void choose(p.key), primary: true }
          else if (theirs && next) button = { label: keepLabel(current), act: () => void keep(), primary: true }
          else if (theirs) button = { label: 'Manage plan', act: () => void manage(), primary: false }
          else if (coming) button = null
          else
            button = {
              label: current.key === p.key ? `Switch to ${billed(interval)}` : `Switch to ${p.name}`,
              act: () => void choose(p.key),
              primary: false,
              off: next !== null,
            }
          return (
            <article key={p.key} className={i === config.plans.length - 1 ? 'plan-card featured' : 'plan-card'}>
              <h2>
                {p.name}
                {theirs && <span className="yours">Your plan</span>}
                {coming && next && <span className="yours">From {date(next.at)}</span>}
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
              {button && (
                <Button kind={button.primary ? 'primary' : 'normal'} wide onClick={button.act} disabled={busy || !config.buyable || button.off}>
                  {button.label}
                </Button>
              )}
            </article>
          )
        })}
      </div>
      {current && !next && <p className="muted fine">Moving up, you pay only the difference for the rest of this period. Moving down starts when the period ends.</p>}
      <p className="muted fine">Prices in US dollars, VAT included. Stripe handles the payment, and you can cancel any time.</p>
    </div>,
  )
}
