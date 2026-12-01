// Which page an address is. The signed-in ones (the library, a clip, the
// account) share one store of the account's clips, so moving between them
// is instant; the pages anyone sees stand alone.

import { useEffect, useState } from 'react'
import { getAccount } from './api'
import { Library } from './library/Library'
import { filterOf } from './library/model'
import { Account } from './pages/Account'
import { Code } from './pages/Code'
import { Confirm } from './pages/Confirm'
import { Delete } from './pages/Delete'
import { Done } from './pages/Done'
import { Login } from './pages/Login'
import { Plans } from './pages/Plans'
import { Problem } from './pages/Problem'
import { Thanks } from './pages/Thanks'
import { Player } from './player/Player'
import { after, Link, useLocation } from './router'
import { Notice } from './shell/PublicShell'
import { StoreProvider } from './store'
import { Toasts } from './ui/Toast'

export function App() {
  const { path } = useLocation()

  // Anyone's.
  if (path === '/login') return <Login />
  if (path === '/login/code') return <Code />
  const request = after(path, '/authorize/')
  if (request) return <Confirm id={request} />
  if (path === '/done') return <Done />
  if (path === '/thanks') return <Thanks />
  if (path === '/problem') return <Problem />
  if (path === '/plans') return <PlansGate />

  // Signed in.
  const filter = filterOf(path)
  const clip = after(path, '/clips/')
  if (filter || clip || path === '/account' || path === '/delete') {
    return (
      <StoreProvider>
        <Toasts>
          {filter ? <Library filter={filter} /> : clip ? <Player id={clip} /> : path === '/account' ? <Account /> : <Delete />}
        </Toasts>
      </StoreProvider>
    )
  }
  return <NotFound />
}

/** Plans: in the app's frame when signed in, the site's when not. */
function PlansGate() {
  const [signed, setSigned] = useState<boolean | undefined>()
  useEffect(() => {
    getAccount().then(
      (a) => setSigned(!!a),
      () => setSigned(false),
    )
  }, [])
  if (signed === undefined) return null
  return signed ? (
    <StoreProvider>
      <Toasts>
        <Plans inApp />
      </Toasts>
    </StoreProvider>
  ) : (
    <Plans />
  )
}

function NotFound() {
  return (
    <Notice
      title="This page isn’t here"
      text="The address isn’t quite right."
      button={{ label: 'Your clips', href: '/' }}
      right={
        <Link className="btn ghost" href="/login">
          Sign in
        </Link>
      }
    />
  )
}
