import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './App'
import './theme.css'
import './base.css'
import './ui/ui.css'
import './shell/shell.css'
import './library/library.css'
import './player/player.css'
import './pages/pages.css'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
