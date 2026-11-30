// The plans: Free, Plus and Pro, priced monthly (or yearly, for someone who
// pays yearly already, or who chose it). Choosing one goes to Stripe's
// Checkout. Someone with a plan switches (another plan, or monthly to yearly
// and back) on Stripe's page confirming that change, which shows what's due;
// a move down waits for the end of what's paid for, and until then it can
// be called off (Keep), but nothing else chosen.

import { useEffect, useState } from 'react'
import { getAccount, getConfig, go, post, type Account, type Config } from '../api'
import { billed, date, dollars, perMonth, storage } from '../format'
import { Link, navigate, query, useLocation } from '../router'
import { ErrorText, Loading, Nav, Page } from '../ui'
import { keepLabel } from './Home'

const LINES = ['Links that never stop working', 'Links in original quality', 'Free up space on your computer']

export function Plans() {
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
      (e) => setError(e instanceof Error ? e.message : String(e)),
    )
  }, [])

  if (!config || account === undefined) return error ? <Page title="Plans"><ErrorText>{error}</ErrorText></Page> : <Loading />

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
      setError(e instanceof Error ? e.message : String(e))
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

  return (
    <Page
      title="Plans"
      bar={
        account ? (
          <Nav />
        ) : (
          <Link className="button quiet" href={`/login${query({ next: '/plans' })}`}>
            Sign in
          </Link>
        )
      }
    >
      <div className="plans">
        <h1>Plans</h1>
        <p className="lead">
          Everything in HasteClip is free. Plans add cloud storage for your clips, and share links that never stop working.
        </p>
        <div className="toggle" role="radiogroup" aria-label="Billing">
          <button type="button" role="radio" aria-checked={!yearly} onClick={() => setYearly(false)}>
            Monthly
          </button>
          <button type="button" role="radio" aria-checked={yearly} onClick={() => setYearly(true)}>
            Yearly <span>Save {config.yearly_saving}%</span>
          </button>
        </div>
        <ErrorText>{error}</ErrorText>
        {!config.buyable && <p className="fine">Plans can’t be bought yet.</p>}
        {current && next && (
          <p className="fine">
            Your plan changes to {next.name}, {billed(next.interval)}, on {date(next.at)}. To choose another, keep your plan
            first.
          </p>
        )}
        <div className="cards">
          <article className="card">
            <h2>
              Free{account && !current && <span className="yours">Your plan</span>}
            </h2>
            <p className="price">$0</p>
            <p className="note">No account needed.</p>
            <ul>
              <li>Recording, clipping and editing</li>
              <li>Share links up to 100 MB each</li>
              <li>Links stay up while they’re watched (90 days at a time)</li>
            </ul>
          </article>
          {config.plans.map((p, i) => {
            const theirs = current?.key === p.key && current.interval === interval
            const coming = next?.key === p.key && next.interval === interval
            // Its button: choosing it, switching to it, keeping it (a change
            // waits), or the plan as it is. The change that waits has none.
            let button: { label: string; act: () => void; quiet: boolean; off?: boolean } | null
            if (!current) button = { label: `Choose ${p.name}`, act: () => choose(p.key), quiet: false }
            else if (theirs && next) button = { label: keepLabel(current), act: keep, quiet: false }
            else if (theirs) button = { label: 'Manage plan', act: manage, quiet: true }
            else if (coming) button = null
            else
              button = {
                label: current.key === p.key ? `Switch to ${billed(interval)}` : `Switch to ${p.name}`,
                act: () => choose(p.key),
                quiet: true,
                off: next !== null,
              }
            return (
              <article key={p.key} className={i === config.plans.length - 1 ? 'card featured' : 'card'}>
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
                    <li key={l}>{l}</li>
                  ))}
                </ul>
                {button && (
                  <button
                    className={button.quiet ? 'button quiet wide' : 'button wide'}
                    type="button"
                    onClick={button.act}
                    disabled={busy || !config.buyable || button.off}
                  >
                    {button.label}
                  </button>
                )}
              </article>
            )
          })}
        </div>
        {current && !next && (
          <p className="fine">
            Moving up, you pay only the difference for the rest of this period. Moving down starts when the period ends.
          </p>
        )}
        <p className="fine">Prices in US dollars, VAT included. Stripe handles the payment, and you can cancel any time.</p>
      </div>
    </Page>
  )
}
