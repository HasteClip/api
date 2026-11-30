// Which page an address is.

import { useLocation } from './router'
import { Notice } from './ui'
import { Login } from './pages/Login'
import { Code } from './pages/Code'
import { Confirm } from './pages/Confirm'
import { Done } from './pages/Done'
import { Thanks } from './pages/Thanks'
import { Home } from './pages/Home'
import { Plans } from './pages/Plans'
import { Delete } from './pages/Delete'
import { Problem } from './pages/Problem'

export function App() {
  const { path } = useLocation()
  if (path === '/') return <Home />
  if (path === '/login') return <Login />
  if (path === '/login/code') return <Code />
  if (path.startsWith('/authorize/')) return <Confirm id={decodeURIComponent(path.slice('/authorize/'.length))} />
  if (path === '/done') return <Done />
  if (path === '/thanks') return <Thanks />
  if (path === '/plans') return <Plans />
  if (path === '/delete') return <Delete />
  if (path === '/problem') return <Problem />
  return <Notice title="This page isn’t here" text="The address isn’t quite right." button={{ label: 'Your account', href: '/' }} />
}
