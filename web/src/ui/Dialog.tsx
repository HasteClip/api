// Dialogs as the app's: 380 px, a title, a line or two, the buttons at the
// bottom right (the main one last). Esc or a click outside closes it.

import { useEffect, useRef, type FormEvent, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

type Props = {
  title: string
  text?: ReactNode
  children?: ReactNode
  buttons: ReactNode
  onClose: () => void
  /** A form: Enter submits it. */
  onSubmit?: () => void
  width?: number
}

export function Dialog({ title, text, children, buttons, onClose, onSubmit, width = 380 }: Props) {
  const card = useRef<HTMLFormElement>(null)
  const before = useRef<Element | null>(null)

  useEffect(() => {
    before.current = document.activeElement
    const first = card.current?.querySelector<HTMLElement>('input, textarea, [data-autofocus]')
    ;(first ?? card.current?.querySelector<HTMLElement>('button.primary, button.danger, button'))?.focus()
    const keys = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        onClose()
      }
      // Tab stays in the dialog.
      if (e.key === 'Tab' && card.current) {
        const all = [...card.current.querySelectorAll<HTMLElement>('button:not([disabled]), input, a[href], [tabindex="0"]')]
        if (!all.length) return
        const [first, last] = [all[0], all[all.length - 1]]
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault()
          last.focus()
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault()
          first.focus()
        }
      }
    }
    window.addEventListener('keydown', keys, true)
    return () => {
      window.removeEventListener('keydown', keys, true)
      ;(before.current as HTMLElement | null)?.focus?.({ preventScroll: true })
    }
  }, [onClose])

  const submit = (e: FormEvent) => {
    e.preventDefault()
    onSubmit?.()
  }

  return createPortal(
    <div className="scrim" onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <form ref={card} className="dialog" role="dialog" aria-modal="true" aria-label={title} style={{ width }} onSubmit={submit}>
        <h2 className="dialog-title">{title}</h2>
        {text && <div className="dialog-text">{text}</div>}
        {children}
        <div className="dialog-buttons">{buttons}</div>
      </form>
    </div>,
    document.body,
  )
}
