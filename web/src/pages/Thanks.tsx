// Where Stripe sends someone once they've paid for a plan, or confirmed a
// change to theirs (`interval` is there for a change, and `later` for one
// that waits for the end of what's paid for). Signed in here or not (they
// often came from the desktop app), the app switches over by itself.

import { useEffect, useState } from 'react'
import { getConfig } from '../api'
import { billed } from '../format'
import { useLocation } from '../router'
import { Notice } from '../shell/PublicShell'

export function Thanks() {
  const { query: q } = useLocation()
  const [name, setName] = useState('Your plan')
  useEffect(() => {
    getConfig().then((c) => {
      const plan = c.plans.find((p) => p.key === q.get('plan'))
      if (plan) setName(plan.name)
    }, () => {})
  }, [q])
  const interval = q.get('interval')
  const what = interval ? `${name}, ${billed(interval)},` : name
  if (q.get('later'))
    return (
      <Notice
        title="Your plan changes when this period ends"
        text={`You keep what you have until then, and then you’re on ${what.replace(/,$/, '')}. HasteClip shows the change on every computer you’re signed in on: you can close this tab.`}
        button={{ label: 'Your account', href: '/account' }}
      />
    )
  return (
    <Notice
      title="Thanks for supporting HasteClip"
      text={`${what} is ready. HasteClip switches over by itself on every computer you’re signed in on: you can close this tab. Stripe emails your receipt.`}
      button={{ label: 'Your account', href: '/account' }}
    />
  )
}
