// Buttons as the app draws them (`ui_kit.rs`): 30 px tall (26 small),
// normal, primary (the one main action), ghost (quiet until hovered) and
// danger (only for what can't be undone).

import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from 'react'
import { Tip } from './Tip'

type Kind = 'normal' | 'primary' | 'ghost' | 'danger'

type Props = ButtonHTMLAttributes<HTMLButtonElement> & {
  kind?: Kind
  small?: boolean
  icon?: ReactNode
  /** After the words, quieter (a menu's ∨), as the app's `trail`. */
  trail?: ReactNode
  /** A tooltip, and the key that does the same (`Esc`). */
  tip?: string
  keys?: string
  wide?: boolean
}

export const Button = forwardRef<HTMLButtonElement, Props>(function Button(
  { kind = 'normal', small, icon, trail, tip, keys, wide, className, children, type = 'button', ...rest },
  ref,
) {
  const cls = ['btn', kind, small && 'small', wide && 'wide', !children && !trail && 'icon-only', trail && 'trailed', className].filter(Boolean).join(' ')
  const button = (
    <button ref={ref} type={type} className={cls} {...rest}>
      {icon}
      {children && <span>{children}</span>}
      {trail && <span className="btn-trail">{trail}</span>}
    </button>
  )
  return tip ? (
    <Tip text={tip} keys={keys}>
      {button}
    </Tip>
  ) : (
    button
  )
})

/** A link drawn as a button. */
export function ButtonLink({
  kind = 'normal',
  small,
  icon,
  wide,
  className,
  children,
  ...rest
}: React.AnchorHTMLAttributes<HTMLAnchorElement> & { kind?: Kind; small?: boolean; icon?: ReactNode; wide?: boolean }) {
  const cls = ['btn', kind, small && 'small', wide && 'wide', className].filter(Boolean).join(' ')
  return (
    <a className={cls} {...rest}>
      {icon}
      {children && <span>{children}</span>}
    </a>
  )
}
