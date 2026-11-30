// Pieces the pages anyone sees share.

import type { ReactNode } from 'react'
import { PublicShell } from '../shell/PublicShell'

export function ErrorText({ children }: { children: ReactNode }) {
  return children ? (
    <p className="error" role="alert">
      {children}
    </p>
  ) : null
}

/** While a page's data is on its way: the frame, nothing in it yet. */
export function Loading({ title = 'HasteClip' }: { title?: string }) {
  return <PublicShell title={title}>{null}</PublicShell>
}
