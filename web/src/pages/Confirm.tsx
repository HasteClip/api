// "Sign in on this computer?": the desktop app asked to be signed in, and
// this browser already is. Yes sends the browser on to the app.

import { useEffect, useState } from 'react'
import { ApiError, get, getAccount, go, post } from '../api'
import { navigate, query } from '../router'
import { Notice, PublicShell as Page } from '../shell/PublicShell'
import { ErrorText, Loading } from './common'

export function Confirm({ id }: { id: string }) {
  const [device, setDevice] = useState<string | null>(null)
  const [email, setEmail] = useState<string | null>(null)
  const [expired, setExpired] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    ;(async () => {
      try {
        const req = await get<{ device: string }>(`/api/requests/${encodeURIComponent(id)}`)
        const account = await getAccount()
        if (!account) return navigate(`/login${query({ r: id })}`, { replace: true })
        setDevice(req.device)
        setEmail(account.email)
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) setExpired(true)
        else setError(e instanceof Error ? e.message : String(e))
      }
    })()
  }, [id])

  const allow = async () => {
    setBusy(true)
    try {
      const done = await post<{ to: string }>(`/api/requests/${encodeURIComponent(id)}/allow`)
      go(done.to, navigate)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setBusy(false)
    }
  }

  const another = async () => {
    await post('/api/sign-out').catch(() => {})
    navigate(`/login${query({ r: id })}`)
  }

  if (expired) return <Notice title="Sign-in took too long" text="Go back to HasteClip and click Sign in again." />
  if (!device || !email) return error ? <Notice title="Something went wrong" text={error} /> : <Loading />
  return (
    <Page title="Sign in on this computer?">
      <section className="auth">
        <h1>Sign in on this computer?</h1>
        <p className="lead">
          HasteClip on <strong>{device}</strong> will be signed in as <strong>{email}</strong>.
        </p>
        <div className="stack">
          <button className="btn primary wide" type="button" onClick={allow} disabled={busy}>
            Sign in
          </button>
          <ErrorText>{error}</ErrorText>
        </div>
        <p className="fine">
          Not you?{' '}
          <button className="link-button" type="button" onClick={another}>
            Use another account
          </button>
        </p>
      </section>
    </Page>
  )
}
