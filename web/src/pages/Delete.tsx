// Deleting the account: what goes with it, then a box to tick.

import { useEffect, useState, type FormEvent } from 'react'
import { getAccount, post, type Account } from '../api'
import { Link, navigate, query } from '../router'
import { ErrorText, Loading, Notice, Page } from '../ui'

export function Delete() {
  const [account, setAccount] = useState<Account | null>(null)
  const [sure, setSure] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [deleted, setDeleted] = useState(false)

  useEffect(() => {
    getAccount().then(
      (a) => (a ? setAccount(a) : navigate(`/login${query({ next: '/delete' })}`, { replace: true })),
      (e) => setError(e instanceof Error ? e.message : String(e)),
    )
  }, [])

  const remove = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    try {
      await post('/api/account/delete')
      setDeleted(true)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      setBusy(false)
    }
  }

  if (deleted)
    return (
      <Notice
        title="Your account is deleted"
        text="Its plan, links and sign-ins are gone. HasteClip on your computers keeps working, signed out."
        button={{ label: 'HasteClip', href: 'https://hasteclip.com' }}
      />
    )
  if (!account) return error ? <Page title="Delete your account"><ErrorText>{error}</ErrorText></Page> : <Loading />
  return (
    <Page
      title="Delete your account"
      bar={
        <Link className="button quiet" href="/">
          Your account
        </Link>
      }
    >
      <section className="auth">
        <h1>Delete your account?</h1>
        <p className="lead">{account.email}</p>
        <ul className="consequences">
          {account.plan && <li>Your {account.plan.name} plan ends now.</li>}
          {account.links === 1 && <li>Your shared link stops working.</li>}
          {account.links > 1 && <li>Your {account.links} shared links stop working.</li>}
          <li>Every computer signed in to it is signed out. HasteClip keeps working on them, and your clips on them stay.</li>
          <li>This can’t be undone.</li>
        </ul>
        <form className="stack" onSubmit={remove}>
          <label className="check">
            <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} required /> I understand
          </label>
          <ErrorText>{error}</ErrorText>
          <button className="button danger wide" type="submit" disabled={busy || !sure}>
            Delete my account
          </button>
        </form>
      </section>
    </Page>
  )
}
