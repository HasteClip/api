// Sign in: the email to send a code to, or Google or Discord. Opened by the
// desktop app with `r` (its request), it says which computer it's for; with
// `next`, it goes there once signed in.

import { useEffect, useState, type FormEvent } from 'react'
import { ApiError, getAccount, getConfig, get, post, type Config } from '../api'
import { navigate, query, useLocation } from '../router'
import { Notice, PublicShell as Page } from '../shell/PublicShell'
import { ErrorText, Loading } from './common'

export function Login() {
  const { query: q } = useLocation()
  const r = q.get('r') ?? ''
  const next = q.get('next') ?? ''
  const [config, setConfig] = useState<Config | null>(null)
  const [device, setDevice] = useState<string | null>(null)
  const [expired, setExpired] = useState(false)
  const [ready, setReady] = useState(false)
  const [email, setEmail] = useState(q.get('email') ?? '')
  const [error, setError] = useState('')
  const [sending, setSending] = useState(false)

  useEffect(() => {
    let live = true
    ;(async () => {
      // Signed in already, and no computer waiting: nothing to do here.
      if (!r && (await getAccount().catch(() => null))) return navigate(next || '/', { replace: true })
      if (r) {
        try {
          const req = await get<{ device: string }>(`/api/requests/${encodeURIComponent(r)}`)
          if (live) setDevice(req.device)
        } catch (e) {
          if (live && e instanceof ApiError && e.status === 404) setExpired(true)
        }
      }
      const c = await getConfig().catch(() => null)
      if (live) {
        setConfig(c)
        setReady(true)
      }
    })()
    return () => {
      live = false
    }
  }, [r, next])

  const send = async (e: FormEvent) => {
    e.preventDefault()
    setSending(true)
    setError('')
    try {
      const sent = await post<{ email: string }>('/api/login', { email, request: r, next })
      navigate(`/login/code${query({ email: sent.email, r, next })}`)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      setSending(false)
    }
  }

  if (q.has('deleted'))
    return (
      <Notice
        title="Your account is deleted"
        text="Its plan, its clips in the cloud, its links and its sign-ins are gone. HasteClip on your computers keeps working, signed out."
        button={{ label: 'HasteClip', href: 'https://hasteclip.com' }}
      />
    )
  if (expired) return <Notice title="Sign-in took too long" text="Go back to HasteClip and click Sign in again." />
  if (!ready) return <Loading />
  const carry = query({ r, next })
  return (
    <Page title="Sign in">
      <section className="auth">
        <h1>Sign in to HasteClip</h1>
        {device ? (
          <p className="lead">
            To finish signing in on <strong>{device}</strong>.
          </p>
        ) : (
          <p className="lead">For your plan, and links that follow you to every computer. Sharing a clip never needs an account.</p>
        )}
        {config && config.providers.length > 0 && (
          <>
            <div className="providers">
              {config.providers.map((p) => (
                <a key={p.key} className="btn wide" href={`/oauth/${p.key}${carry}`}>
                  Continue with {p.name}
                </a>
              ))}
            </div>
            <p className="or">
              <span>or</span>
            </p>
          </>
        )}
        <form className="stack" onSubmit={send}>
          <label className="field">
            Email
            <input className="input big"
              type="email"
              name="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              autoComplete="email"
              spellCheck={false}
              required
              autoFocus
            />
          </label>
          <ErrorText>{error}</ErrorText>
          <button className="btn primary wide" type="submit" disabled={sending}>
            Email me a code
          </button>
        </form>
        <p className="fine">No password: we email you a 6-digit code.</p>
      </section>
    </Page>
  )
}
