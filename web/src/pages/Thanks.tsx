// Where Checkout sends someone once they've paid. Signed in here or not
// (they often bought from the desktop app), the app switches over by itself.

import { useEffect, useState } from 'react'
import { getConfig } from '../api'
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
  return (
    <Notice
      title="Thanks for supporting HasteClip"
      text={`${name} is ready. HasteClip switches over by itself on every computer you’re signed in on: you can close this tab. Stripe emails your receipt.`}
      button={{ label: 'Your account', href: '/account' }}
    />
  )
}
