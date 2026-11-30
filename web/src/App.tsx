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
import { Clips } from './pages/Clips'
import { Player } from './pages/Player'
import { Deleted } from './pages/Deleted'

export function App() {
  const { path } = useLocation()
  if (path === '/') return <Clips />
  if (path.startsWith('/clips/')) return <Player id={decodeURIComponent(path.slice('/clips/'.length))} />
  if (path === '/deleted') return <Deleted />
  if (path === '/account') return <Home />
  if (path === '/login') return <Login />
  if (path === '/login/code') return <Code />
  if (path.startsWith('/authorize/')) return <Confirm id={decodeURIComponent(path.slice('/authorize/'.length))} />
  if (path === '/done') return <Done />
  if (path === '/thanks') return <Thanks />
  if (path === '/plans') return <Plans />
  if (path === '/delete') return <Delete />
  if (path === '/problem') return <Problem />
  return <Notice title="This page isn’t here" text="The address isn’t quite right." button={{ label: 'Your clips', href: '/' }} />
}
