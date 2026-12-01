// Toasts as the app's: a line at the bottom saying what just happened, in
// the past tense ("Moved to osu!"), with Undo where it can be undone.

import { createContext, useCallback, useContext, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

type Toast = { id: number; icon?: ReactNode; text: string; error?: boolean; action?: { label: string; run: () => void } }

type Say = (t: Omit<Toast, 'id'>) => void

const Ctx = createContext<Say>(() => {})

export const useToast = () => useContext(Ctx)

export function Toasts({ children }: { children: ReactNode }) {
  const [list, setList] = useState<Toast[]>([])
  const next = useRef(1)

  const say = useCallback<Say>((t) => {
    const id = next.current++
    setList((l) => [...l.slice(-2), { ...t, id }])
    window.setTimeout(() => setList((l) => l.filter((x) => x.id !== id)), t.action ? 8000 : t.error ? 7000 : 4000)
  }, [])

  return (
    <Ctx.Provider value={say}>
      {children}
      {createPortal(
        <div className="toasts" role="status" aria-live="polite">
          {list.map((t) => (
            <div key={t.id} className={t.error ? 'toast error' : 'toast'}>
              {t.icon && <span className="toast-icon">{t.icon}</span>}
              <span className="toast-text">{t.text}</span>
              {t.action && (
                <button
                  type="button"
                  className="toast-action"
                  onClick={() => {
                    t.action?.run()
                    setList((l) => l.filter((x) => x.id !== t.id))
                  }}
                >
                  {t.action.label}
                </button>
              )}
            </div>
          ))}
        </div>,
        document.body,
      )}
    </Ctx.Provider>
  )
}
