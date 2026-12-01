// A clip's card, as the app draws it (`library_view.rs`): the picture (16:9)
// with its length (scissors when it's edited) and "Shared", the check
// circle and Share on hover, and below it the title, the game and the size.

import { CheckCircle, Circle, Export, LinkSimple, Scissors, CloudArrowUp } from '@phosphor-icons/react'
import { memo, type DragEvent, type MouseEvent } from 'react'
import { clipUrl, type CloudClip } from '../api'
import { clipSize, date, length, savedAt } from '../format'
import { GameIcon } from './GameIcon'
import { isEdited, folderOf, titleOf } from './model'

/** What's carried when cards are dragged (their ids, a line each). */
export const DRAG_TYPE = 'application/x-hasteclip-clips'

type Props = {
  clip: CloudClip
  href: string
  selected: boolean
  selecting: boolean
  /** For a clip in Recently deleted: when it goes for good. */
  goesOn?: string
  onOpen: (e: MouseEvent) => void
  onSelect: (e: MouseEvent) => void
  onShare?: () => void
  onMenu: (e: MouseEvent) => void
  dragIds: () => string[]
}

export const Card = memo(function Card({ clip, href, selected, selecting, goesOn, onOpen, onSelect, onShare, onMenu, dragIds }: Props) {
  const title = titleOf(clip)
  const uploading = clip.state !== 'ready'
  const kept = clip.size - clip.original_size
  const folder = folderOf(clip)
  const game = folder ?? 'Other'

  const drag = (e: DragEvent) => {
    const ids = dragIds()
    e.dataTransfer.setData(DRAG_TYPE, ids.join('\n'))
    e.dataTransfer.effectAllowed = 'copyMove'
    const pic = (e.currentTarget as HTMLElement).querySelector('.card-pic img, img')
    if (pic) e.dataTransfer.setDragImage(pic, 64, 36)
  }

  return (
    <div
      className={['card', selected && 'selected', selecting && 'selecting', uploading && 'uploading'].filter(Boolean).join(' ')}
      onContextMenu={onMenu}
    >
      <a
        className="card-pic"
        href={href}
        onClick={onOpen}
        draggable={!uploading && !goesOn}
        onDragStart={drag}
        aria-label={title}
        tabIndex={0}
      >
        {clip.has_thumb ? <img src={clipUrl(clip.id, 'thumb')} alt="" loading="lazy" decoding="async" draggable={false} /> : <span className="card-blank" />}
        <span className="card-pills-r">
          {uploading ? (
            <span className="pill">
              <CloudArrowUp size={12} weight="bold" /> Uploading
            </span>
          ) : (
            <span className="pill tnum">
              {isEdited(clip) && <Scissors size={12} weight="bold" />}
              {length(clip.duration_ms)}
            </span>
          )}
        </span>
        {clip.link && !goesOn && (
          <span className="card-pills-l">
            <span className="pill">
              <LinkSimple size={12} weight="bold" /> Shared
            </span>
          </span>
        )}
      </a>
      {!uploading && (
        <button
          type="button"
          className="card-check"
          onClick={onSelect}
          aria-label={selected ? `Deselect ${title}` : `Select ${title}`}
          aria-pressed={selected}
        >
          {selected ? <CheckCircle size={22} weight="fill" /> : <Circle size={22} weight="bold" />}
        </button>
      )}
      {onShare && !uploading && !goesOn && (
        <button type="button" className="card-share" onClick={onShare} aria-label={`Share ${title}`}>
          <Export size={15} weight="bold" />
        </button>
      )}
      <div className="card-caption">
        <a className="card-title" href={href} onClick={onOpen} title={title} tabIndex={-1}>
          {title}
        </a>
        <div className="card-meta">
          {goesOn ? (
            <span>Goes for good on {date(goesOn)}</span>
          ) : (
            <>
              <span className="card-game">
                <GameIcon name={folder} size={15} />
                <span>{game}</span>
              </span>
              <span className="card-size tnum" title={clip.recorded_at ? savedAt(clip.recorded_at) : undefined}>
                {clipSize(kept)}
                {clip.original_size > 0 && <span className="card-orig"> ({clipSize(clip.original_size)})</span>}
              </span>
            </>
          )}
        </div>
      </div>
    </div>
  )
})
