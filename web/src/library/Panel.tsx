// The library's panel, as the app's (`library_view.rs`): "Clips" and the
// search, then on a glass card: All clips, Shared, Recently deleted, the
// game folders and the collections, each with its count. Clips dragged onto
// a folder move there; onto a collection, they're added to it.

import { FolderSimple, FolderSimplePlus, LinkSimple, MagnifyingGlass, Plus, SquaresFour, Trash, X } from '@phosphor-icons/react'
import { forwardRef, useState, type DragEvent, type ReactNode } from 'react'
import { clipUrl, type CloudClip, type Storage } from '../api'
import { bytes, storage as storageText } from '../format'
import { Link } from '../router'
import { DRAG_TYPE } from './Card'
import { GameIcon } from './GameIcon'
import { filterPath, folderOf, inFilter, isLive, type Collection, type Collections, type Filter } from './model'

const same = (a: Filter, b: Filter) => filterPath(a) === filterPath(b)

type RowProps = {
  to: Filter
  current: Filter
  icon: ReactNode
  label: string
  count?: number
  search: string
  onDrop?: (ids: string[]) => void
  /** Its own menu (a right-click), if it has one. */
  onMenu?: (at: { x: number; y: number }) => void
}

function Row({ to, current, icon, label, count, search, onDrop, onMenu }: RowProps) {
  const [over, setOver] = useState(false)
  const accepts = (e: DragEvent) => onDrop && e.dataTransfer.types.includes(DRAG_TYPE)
  return (
    <Link
      href={filterPath(to) + (search ? `?q=${encodeURIComponent(search)}` : '')}
      className={['panel-row', same(to, current) && 'on', over && 'drop'].filter(Boolean).join(' ')}
      aria-current={same(to, current) ? 'page' : undefined}
      onContextMenu={(e) => {
        if (!onMenu) return
        e.preventDefault()
        onMenu({ x: e.clientX, y: e.clientY })
      }}
      onDragOver={(e) => {
        if (!accepts(e)) return
        e.preventDefault()
        e.dataTransfer.dropEffect = to.kind === 'collection' ? 'copy' : 'move'
        setOver(true)
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        setOver(false)
        if (!accepts(e)) return
        e.preventDefault()
        const ids = e.dataTransfer.getData(DRAG_TYPE).split('\n').filter(Boolean)
        if (ids.length) onDrop?.(ids)
      }}
    >
      <span className="panel-icon">{icon}</span>
      <span className="panel-label">{label}</span>
      {count !== undefined && <span className="panel-count tnum">{count}</span>}
    </Link>
  )
}

type Props = {
  clips: CloudClip[]
  current: Filter
  folders: string[]
  collections: Collections
  search: string
  onSearch: (q: string) => void
  storage: Storage | null | undefined
  onMove: (ids: string[], folder: string | null) => void
  onCollect: (ids: string[], id: string) => void
  onNewCollection: (ids: string[]) => void
  onCollectionMenu: (c: Collection, at: { x: number; y: number }) => void
}

export const Panel = forwardRef<HTMLInputElement, Props>(function Panel(
  { clips, current, folders, collections, search, onSearch, storage, onMove, onCollect, onNewCollection, onCollectionMenu },
  searchRef,
) {
  const live = clips.filter(isLive)
  const n = (f: Filter) => clips.filter((c) => inFilter(c, f, collections)).length
  const shared = n({ kind: 'shared' })
  const deleted = n({ kind: 'deleted' })
  const loose = live.filter((c) => folderOf(c) === null).length
  const cover = (id: string) => live.find((c) => c.has_thumb && inFilter(c, { kind: 'collection', id }, collections))
  // The glass: the newest clips' pictures, blurred, behind the card.
  const glow = live.filter((c) => c.has_thumb).slice(0, 3)
  const [newOver, setNewOver] = useState(false)

  return (
    <aside className="panel">
      <div className="panel-head">
        <h1>Clips</h1>
        <label className="search">
          <MagnifyingGlass size={15} />
          <input
            ref={searchRef}
            type="search"
            placeholder="Search"
            value={search}
            onChange={(e) => onSearch(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape' && search) {
                e.stopPropagation()
                onSearch('')
              }
            }}
            aria-label="Search your clips"
            spellCheck={false}
          />
          {search ? (
            <button type="button" className="search-clear" onClick={() => onSearch('')} aria-label="Clear the search">
              <X size={12} weight="bold" />
            </button>
          ) : (
            <kbd className="search-key">{navigator.platform.startsWith('Mac') ? '⌘F' : 'Ctrl F'}</kbd>
          )}
        </label>
      </div>
      <div className="glass">
        <div className="glass-light" aria-hidden>
          {glow.map((c, i) => (
            <img key={c.id} src={clipUrl(c.id, 'thumb')} alt="" style={{ top: `${i * 30}%` }} />
          ))}
        </div>
        <nav className="glass-rows" aria-label="Your clips">
          <Row to={{ kind: 'all' }} current={current} icon={<SquaresFour size={18} weight="fill" />} label="All clips" count={live.length} search={search} />
          {shared > 0 && <Row to={{ kind: 'shared' }} current={current} icon={<LinkSimple size={18} />} label="Shared" count={shared} search={search} />}
          {(deleted > 0 || current.kind === 'deleted') && (
            <Row to={{ kind: 'deleted' }} current={current} icon={<Trash size={17} weight="fill" />} label="Recently deleted" count={deleted} search={search} />
          )}
          {folders.length > 0 && <p className="panel-group">Games</p>}
          {folders.map((name) => (
            <Row
              key={name}
              to={{ kind: 'folder', name }}
              current={current}
              icon={<GameIcon name={name} />}
              label={name}
              count={n({ kind: 'folder', name })}
              search={search}
              onDrop={(ids) => onMove(ids, name)}
            />
          ))}
          {folders.length > 0 && loose > 0 && (
            <Row
              to={{ kind: 'other' }}
              current={current}
              icon={<FolderSimple size={18} weight="fill" />}
              label="Other"
              count={loose}
              search={search}
              onDrop={(ids) => onMove(ids, null)}
            />
          )}
          <p className="panel-group">Collections</p>
          {collections.list.map((col) => {
            const c = cover(col.id)
            return (
              <Row
                key={col.id}
                to={{ kind: 'collection', id: col.id }}
                current={current}
                icon={c ? <img className="cover" src={clipUrl(c.id, 'thumb')} alt="" /> : <FolderSimple size={18} />}
                label={col.name}
                count={n({ kind: 'collection', id: col.id })}
                search={search}
                onDrop={(ids) => onCollect(ids, col.id)}
                onMenu={(at) => onCollectionMenu(col, at)}
              />
            )
          })}
          <button
            type="button"
            className={newOver ? 'panel-row new drop' : 'panel-row new'}
            onClick={() => onNewCollection([])}
            onDragOver={(e) => {
              if (!e.dataTransfer.types.includes(DRAG_TYPE)) return
              e.preventDefault()
              setNewOver(true)
            }}
            onDragLeave={() => setNewOver(false)}
            onDrop={(e) => {
              setNewOver(false)
              const ids = e.dataTransfer.getData(DRAG_TYPE).split('\n').filter(Boolean)
              if (ids.length) {
                e.preventDefault()
                onNewCollection(ids)
              }
            }}
          >
            <span className="panel-icon">{newOver ? <FolderSimplePlus size={18} /> : <Plus size={16} />}</span>
            <span className="panel-label">New collection</span>
          </button>
          {collections.list.length === 0 && <p className="panel-hint">Keep your best clips together, like “Ace clutches”. Drag clips here.</p>}
        </nav>
      </div>
      {storage && storage.quota > 0 && (
        <Link href="/account" className="panel-storage">
          <span className="panel-storage-words">
            <span>Cloud storage</span>
            <span className="tnum">
              {bytes(storage.used)} of {storageText(storage.quota)}
            </span>
          </span>
          <span className={storage.used / storage.quota > 0.9 ? 'meter warn' : 'meter'}>
            <span style={{ width: `${Math.min(100, (storage.used / storage.quota) * 100)}%` }} />
          </span>
        </Link>
      )}
    </aside>
  )
})
