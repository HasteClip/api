// The plans: Free, Plus and Pro, priced monthly (or yearly, for someone who
// pays yearly already, or who chose it). Choosing one goes to Stripe's
// Checkout; someone with a plan changes it in Stripe's portal instead.

import { useEffect, useState } from 'react'
import { getAccount, getConfig, go, post, type Account, type Config } from '../api'
import { dollars, perMonth, storage } from '../format'
import { Link, navigate, query, useLocation } from '../router'
import { ErrorText, Loading, Page } from '../ui'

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
  const current = account?.plan?.key ?? null
  const setYearly = (y: boolean) => navigate(`/plans${query({ interval: y ? 'year' : 'month' })}`, { replace: true })

  const choose = async (key: string) => {
    setError('')
    if (!account) return navigate(`/login${query({ next: `/plans?interval=${interval}` })}`)
    setBusy(true)
    try {
      const page = current
        ? await post<{ url: string }>('/api/billing/manage')
        : await post<{ url: string }>('/api/billing/checkout', { plan: key, interval })
      go(page.url, navigate)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setBusy(false)
    }
  }

  return (
    <Page
      title="Plans"
      bar={
        account ? (
          <Link className="button quiet" href="/">
            Your account
          </Link>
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
            const theirs = current === p.key
            const label = theirs ? 'Manage plan' : current ? `Switch to ${p.name}` : `Choose ${p.name}`
            return (
              <article key={p.key} className={i === config.plans.length - 1 ? 'card featured' : 'card'}>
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
                    <li key={l}>{l}</li>
                  ))}
                </ul>
                <button
                  className={theirs || current ? 'button quiet wide' : 'button wide'}
                  type="button"
                  onClick={() => choose(p.key)}
                  disabled={busy || !config.buyable}
                >
                  {label}
                </button>
              </article>
            )
          })}
        </div>
        <p className="fine">Prices in US dollars, VAT included. Stripe handles the payment, and you can cancel any time.</p>
      </div>
    </Page>
  )
}
