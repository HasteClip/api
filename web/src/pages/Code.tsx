// The code from the email. Six digits typed (or pasted, or filled in by the
// phone) sign in at once; where to go then is the server's to say.

import { useRef, useState, type FormEvent } from 'react'
import { go, post } from '../api'
import { Link, navigate, query, useLocation } from '../router'
import { PublicShell as Page } from '../shell/PublicShell'
import { ErrorText } from './common'

export function Code() {
  const { query: q } = useLocation()
  const email = q.get('email') ?? ''
  const r = q.get('r') ?? ''
  const next = q.get('next') ?? ''
  const [code, setCode] = useState('')
  const [error, setError] = useState('')
  const [resent, setResent] = useState(false)
  const [busy, setBusy] = useState(false)
  const input = useRef<HTMLInputElement>(null)

  const check = async (typed: string) => {
    setBusy(true)
    setError('')
    try {
      const done = await post<{ to: string }>('/api/login/code', { email, code: typed })
      go(done.to, navigate)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
      setBusy(false)
      setCode('')
      input.current?.focus()
    }
  }

  const typed = (value: string) => {
    const digits = value.replace(/[^0-9]/g, '').slice(0, 6)
    setCode(digits)
    if (digits.length === 6 && !busy) void check(digits)
  }

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (code.length === 6) void check(code)
  }

  const resend = async () => {
    setError('')
    setResent(false)
    try {
      await post('/api/login', { email, request: r, next })
      setResent(true)
      input.current?.focus()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }

  return (
    <Page title="Check your email">
      <section className="auth">
        <h1>Check your email</h1>
        <p className="lead">
          We sent a code to <strong>{email}</strong>. It works for 10 minutes.
        </p>
        {resent && (
          <p className="ok" role="status">
            A new code is on its way. Only the newest one works.
          </p>
        )}
        <form className="stack" onSubmit={submit}>
          <label className="field">
            Code
            <input
              ref={input}
              className="input big code-input"
              name="code"
              value={code}
              onChange={(e) => typed(e.target.value)}
              inputMode="numeric"
              autoComplete="one-time-code"
              maxLength={9}
              required
              autoFocus
              disabled={busy}
            />
          </label>
          <ErrorText>{error}</ErrorText>
          <button className="btn primary wide" type="submit" disabled={busy || code.length < 6}>
            Sign in
          </button>
        </form>
        <p className="fine">
          Didn’t get it? Look in spam, or{' '}
          <button className="link-button" type="button" onClick={resend}>
            send a new code
          </button>
          .{' '}
          <Link href={`/login${query({ r, next, email })}`}>Use another email</Link>
        </p>
      </section>
    </Page>
  )
}
