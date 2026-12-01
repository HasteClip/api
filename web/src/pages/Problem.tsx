// Why signing in didn't go on, when the server sent the browser here (from
// an email's link, Google or Discord, or the desktop app's request).

import { useLocation } from '../router'
import { Notice } from '../shell/PublicShell'

const PROVIDERS: Record<string, string> = { google: 'Google', discord: 'Discord' }

export function Problem() {
  const { query: q } = useLocation()
  const p = PROVIDERS[q.get('provider') ?? ''] ?? 'it'
  const signIn = { label: 'Sign in', href: '/login' }
  switch (q.get('why')) {
    case 'bad-request':
      return <Notice title="This sign-in link isn’t right" text="Go back to HasteClip and click Sign in again." />
    case 'request-expired':
      return <Notice title="Sign-in took too long" text="Go back to HasteClip and click Sign in again." />
    case 'link-elsewhere':
      return (
        <Notice
          title="Type the code instead"
          text="This link signs in only the browser where you asked for the code. Type the 6-digit code from the same email there."
        />
      )
    case 'link-expired':
      return (
        <Notice
          title="This link has expired"
          text="Sign-in links work for 10 minutes, and only the newest one does. Ask for a new one."
          button={signIn}
        />
      )
    case 'oauth-unfinished':
      return <Notice title={`Signing in with ${p} didn’t finish`} text="Start again, or sign in with a code we email you." button={signIn} />
    case 'unverified':
      return (
        <Notice
          title={`Your ${p} email isn’t verified`}
          text={`Verify it with ${p}, or sign in with a code we email you instead.`}
          button={{ label: 'Sign in with a code', href: '/login' }}
        />
      )
    case 'taken':
      return (
        <Notice
          title={`That ${p} account is in use`}
          text="It already signs in to another HasteClip account. Unlink it there first."
          button={{ label: 'Your account', href: '/account' }}
        />
      )
    case 'banned':
      return <Notice title="This account can’t sign in" text="It was closed for breaking HasteClip’s rules." />
    default:
      return (
        <Notice
          title="Something went wrong"
          text="Something went wrong on our side. Try again in a bit."
          button={{ label: 'Try again', href: '/' }}
        />
      )
  }
}
