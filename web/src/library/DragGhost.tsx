// The clips being dragged, under the pointer, as the app draws them
// (`library_view.rs`, `finish_drag`): the picked-up clip's picture, 128×72
// with a white edge, a stack behind it and how many when there are several,
// and what letting go does, under it, once that's somewhere that takes them.

import { useSyncExternalStore } from 'react'
import { createPortal } from 'react-dom'
import { clipUrl } from '../api'
import { dragNow, subscribeDrag } from './drag'

export function DragGhost() {
  const s = useSyncExternalStore(subscribeDrag, dragNow)
  if (!s) return null
  const n = s.ids.length
  return createPortal(
    <div
      className="drag-ghost"
      style={{ transform: `translate(${s.x + 12}px, ${s.y + 12}px)`, visibility: s.inside ? undefined : 'hidden' }}
      aria-hidden
    >
      <div className="drag-ghost-in">
        <div className="drag-ghost-card">
          {n > 1 && <span className="drag-ghost-behind" />}
          <span className="drag-ghost-pic">{s.clip.has_thumb && <img src={clipUrl(s.clip.id, 'thumb')} alt="" draggable={false} />}</span>
          {n > 1 && <span className="drag-ghost-count tnum">{n}</span>}
        </div>
        {s.target && <span className="drag-ghost-label">{s.target.label}</span>}
      </div>
    </div>,
    document.body,
  )
}
