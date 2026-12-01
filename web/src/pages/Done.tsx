// Where the desktop app sends the browser once it's signed in (or couldn't
// be).

import { useEffect, useState } from 'react'
import { getAccount } from '../api'
import { useLocation } from '../router'
import { Notice } from '../shell/PublicShell'

export function Done() {
  const { query: q } = useLocation()
  const failed = q.has('failed')
  const [email, setEmail] = useState<string | null>(null)
  useEffect(() => {
    if (!failed) getAccount().then((a) => setEmail(a?.email ?? null), () => {})
  }, [failed])
  if (failed)
    return (
      <Notice
        title="Signing in didn’t finish"
        text="HasteClip couldn’t finish signing in. Go back to it and click Sign in again."
      />
    )
  return (
    <Notice
      title="You’re signed in"
      text={
        email
          ? `HasteClip is signed in as ${email}. You can close this tab and go back to it.`
          : 'HasteClip is signed in. You can close this tab and go back to it.'
      }
    />
  )
}
