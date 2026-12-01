// Deleting the account: what goes with it, then a box to tick.

import { useState, type FormEvent } from 'react'
import { post, said } from '../api'
import { count } from '../format'
import { isLive } from '../library/model'
import { Link } from '../router'
import { AppShell } from '../shell/AppShell'
import { useStore } from '../store'
import { Button } from '../ui/Button'

export function Delete() {
  const store = useStore()
  const a = store.account
  const [sure, setSure] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  const remove = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    try {
      await post('/api/account/delete')
      location.href = '/login?deleted=1'
    } catch (err) {
      setError(said(err))
      setBusy(false)
    }
  }

  if (!a) return <AppShell title="Delete your account">{null}</AppShell>
  const clips = (store.clips ?? []).filter((c) => c.state === 'ready').length
  const live = (store.clips ?? []).filter(isLive).length
  return (
    <AppShell title="Delete your account">
      <div className="page">
        <div className="page-head">
          <Link className="btn ghost small" href="/account">
            Account
          </Link>
        </div>
        <form className="page-body delete" onSubmit={remove}>
          <h1>Delete your account?</h1>
          <p className="lead">{a.email}</p>
          <ul className="consequences">
            {clips > 0 && (
              <li>
                {live === 1 ? 'Your clip' : `Your ${count(live, 'clip')}`} in the cloud {live === 1 ? 'is' : 'are'} deleted for good, Recently deleted too. Clips on your computers stay.
              </li>
            )}
            {a.plan && <li>Your {a.plan.name} plan ends now.</li>}
            {a.links === 1 && <li>Your shared link stops working.</li>}
            {a.links > 1 && <li>Your {a.links} shared links stop working.</li>}
            <li>Every computer signed in to it is signed out. HasteClip keeps working on them.</li>
            <li>This can’t be undone.</li>
          </ul>
          <label className="check">
            <input type="checkbox" checked={sure} onChange={(e) => setSure(e.target.checked)} required /> I understand
          </label>
          {error && <p className="error">{error}</p>}
          <div className="acard-buttons">
            <Link className="btn" href="/account">
              Cancel
            </Link>
            <Button kind="danger" type="submit" disabled={busy || !sure}>
              Delete my account
            </Button>
          </div>
        </form>
      </div>
    </AppShell>
  )
}
