// The library, as the app's: the panel, then the heading (the filter's name,
// how many, the order, Collapse all), and the clips by day. Clips are picked
// as in the app (the circle, ⌘ or Ctrl-click, Shift-click for a range, ⌘A),
// and a bar floats over the grid saying what can be done with them.

import {
  ArrowsDownUp,
  CaretDown,
  CaretUpDown,
  DotsThree,
  FolderSimple,
  FolderSimplePlus,
  LinkSimple,
  MagnifyingGlass,
  SquaresFour,
  Trash,
  X,
  ArrowCounterClockwise,
  DownloadSimple,
} from '@phosphor-icons/react'
import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent } from 'react'
import { type CloudClip } from '../api'
import { count, dayHeading } from '../format'
import { AppShell } from '../shell/AppShell'
import { navigate, query, useLocation, useScrollMemory } from '../router'
import { useStore } from '../store'
import { Button, ButtonLink } from '../ui/Button'
import { Menu, spotUnder, useMenu, type MenuEntry } from '../ui/Menu'
import { useClipActions } from './actions'
import { Card } from './Card'
import { setDropRules } from './drag'
import { DragGhost } from './DragGhost'
import { GameIcon } from './GameIcon'
import { Glass } from './Glass'
import {
  byDay,
  collectionsOf,
  deleteWord,
  filterName,
  filterPath,
  folderOf,
  groupsByDay,
  inFilter,
  isLive,
  matchesSearch,
  SORTS,
  sortOf,
  sorted,
  type Filter,
} from './model'
import { Panel } from './Panel'

const FOLDED = 'hasteclip:folded-days'

function readFolded(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(FOLDED) ?? '[]') as string[])
  } catch {
    return new Set()
  }
}

/** The grid's columns, as the app works them out: cards at least 190 px
 *  wide, 16 px apart, six at most (and two on a phone). */
function useColumns(el: React.RefObject<HTMLElement | null>) {
  const [cols, setCols] = useState(4)
  useEffect(() => {
    const node = el.current
    if (!node) return
    // A phone's screen gets two, smaller.
    const ro = new ResizeObserver(([e]) => {
      const w = e.contentRect.width
      setCols(w < 560 ? 2 : Math.min(6, Math.max(1, Math.floor((w + 16) / 206))))
    })
    ro.observe(node)
    return () => ro.disconnect()
  }, [el])
  return cols
}

function useNarrow() {
  const q = '(max-width: 699px)'
  const [narrow, setNarrow] = useState(() => window.matchMedia(q).matches)
  useEffect(() => {
    const m = window.matchMedia(q)
    const on = () => setNarrow(m.matches)
    m.addEventListener('change', on)
    return () => m.removeEventListener('change', on)
  }, [])
  return narrow
}

const mac = navigator.platform.startsWith('Mac')

export function Library({ filter }: { filter: Filter }) {
  const store = useStore()
  const loc = useLocation()
  const q = loc.query.get('q') ?? ''
  const sort = sortOf(loc.query.get('sort'))
  const narrow = useNarrow()
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const [anchor, setAnchor] = useState<string | null>(null)
  const [folded, setFolded] = useState(readFolded)
  const [searching, setSearching] = useState(false)
  const menu = useMenu()
  const [menuEntries, setMenuEntries] = useState<MenuEntry[]>([])
  const scroller = useRef<HTMLDivElement>(null)
  const content = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  // Worked out from the page's content (always there), not the grid itself:
  // that's a new element each time it's shown afresh (loaded, sorted, searched).
  const cols = useColumns(content)
  const actions = useClipActions({
    filter,
    selecting: selected.size > 0,
    onSelect: (ids) => toggle(ids),
  })
  const clips = store.clips

  // Picking clips is for this view: another one starts afresh.
  const viewKey = filterPath(filter)
  useEffect(() => {
    setSelected(new Set())
    setAnchor(null)
  }, [viewKey])

  const deleted = filter.kind === 'deleted'
  const collections = store.collections
  const inView = useMemo(() => (clips ?? []).filter((c) => inFilter(c, filter, collections)), [clips, filter, collections])
  const shown = useMemo(() => {
    const found = inView.filter((c) => matchesSearch(c, q))
    if (deleted) return [...found].sort((a, b) => Date.parse(b.deleted_at ?? '') - Date.parse(a.deleted_at ?? ''))
    return sorted(found, sort)
  }, [inView, q, sort, deleted])
  const days = useMemo(() => (groupsByDay(sort) && !deleted ? byDay(shown) : null), [shown, sort, deleted])
  useScrollMemory(scroller, loc.key + viewKey, clips !== undefined)

  const setQuery = (next: string) => navigate(`${filterPath(filter)}${query({ q: next, sort: sort === 'newest' ? null : sort })}`, { replace: true })
  const setSort = (s: string) => navigate(`${filterPath(filter)}${query({ q, sort: s === 'newest' ? null : s })}`, { replace: true })

  const toggle = useCallback((ids: string[]) => {
    setSelected((s) => {
      const next = new Set(s)
      const all = ids.every((id) => next.has(id))
      for (const id of ids) {
        if (all) next.delete(id)
        else next.add(id)
      }
      return next
    })
    setAnchor(ids[ids.length - 1] ?? null)
  }, [])

  const order = useMemo(() => {
    if (!days) return shown
    return days.filter((d) => !folded.has(d.key)).flatMap((d) => d.clips)
  }, [days, shown, folded])

  const pick = (clip: CloudClip, e: MouseEvent, viaCircle = false) => {
    if (e.shiftKey && anchor && selected.size > 0) {
      const a = order.findIndex((c) => c.id === anchor)
      const b = order.findIndex((c) => c.id === clip.id)
      if (a >= 0 && b >= 0) {
        const [from, to] = a < b ? [a, b] : [b, a]
        setSelected((s) => new Set([...s, ...order.slice(from, to + 1).map((c) => c.id)]))
        return
      }
    }
    if (viaCircle || e.metaKey || e.ctrlKey || selected.size > 0) toggle([clip.id])
  }

  const open = (clip: CloudClip) => (e: MouseEvent) => {
    if (e.button !== 0) return
    e.preventDefault()
    if (clip.state !== 'ready') return
    if (e.metaKey || e.ctrlKey || e.shiftKey || selected.size > 0) return pick(clip, e)
    actions.play(clip)
  }

  const showMenu = (entries: MenuEntry[], at: { x: number; y: number; right?: boolean }) => {
    setMenuEntries(entries)
    menu.open(at)
  }

  const cardMenu = (clip: CloudClip) => (e: MouseEvent) => {
    e.preventDefault()
    if (clip.state !== 'ready') return
    const ids = selected.has(clip.id) ? [...selected] : [clip.id]
    showMenu(actions.menuFor(ids), { x: e.clientX, y: e.clientY })
  }

  const dragIds = (clip: CloudClip) => () => (selected.has(clip.id) ? [...selected] : [clip.id])

  // Clips dragged onto the panel, as the app has it: a folder moves them
  // there, a collection takes them in, New collection makes one with them;
  // not where they all are already.
  useEffect(() => {
    setDropRules({
      label: (ids, on) => {
        const picked = (clips ?? []).filter((c) => ids.includes(c.id))
        switch (on.kind) {
          case 'folder':
            return picked.every((c) => folderOf(c) === on.name) ? null : `Move to ${on.name}`
          case 'other':
            return picked.every((c) => folderOf(c) === null) ? null : 'Move to Other'
          case 'collection': {
            const col = collections.byId.get(on.id)
            return !col || picked.every((c) => collectionsOf(c, collections).includes(on.id)) ? null : `Add to ${col.name}`
          }
          case 'new':
            return 'New collection with it'
        }
      },
      drop: (ids, on) => {
        if (on.kind === 'folder') void actions.moveTo(ids, on.name)
        else if (on.kind === 'other') void actions.moveTo(ids, null)
        else if (on.kind === 'collection') void actions.putIn(ids, on.id, true)
        else actions.newCollection(ids)
      },
    })
  }, [clips, collections, actions])

  // The app's keys.
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      const typing = (e.target as HTMLElement).closest('input, textarea, [contenteditable]')
      const mod = mac ? e.metaKey : e.ctrlKey
      if (mod && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        if (narrow) setSearching(true)
        window.setTimeout(() => searchRef.current?.focus(), 0)
        return
      }
      if (typing || document.querySelector('.menu, .dialog')) return
      if (mod && e.key.toLowerCase() === 'a') {
        e.preventDefault()
        setSelected(new Set(order.filter((c) => c.state === 'ready').map((c) => c.id)))
      } else if (e.key === 'Escape' && selected.size) {
        setSelected(new Set())
      } else if ((e.key === 'Delete' || e.key === 'Backspace') && selected.size) {
        e.preventDefault()
        const ids = [...selected]
        if (deleted) {
          setSelected(new Set())
          actions.forget(ids)
        } else actions.askDelete(ids, () => setSelected(new Set()))
      } else if (e.key === 'F2' && selected.size === 1 && !deleted) {
        e.preventDefault()
        const clip = clips?.find((c) => selected.has(c.id))
        if (clip) actions.rename(clip)
      }
    }
    window.addEventListener('keydown', keys)
    return () => window.removeEventListener('keydown', keys)
  }, [order, selected, clips, actions, deleted, narrow])

  const foldDay = (key: string) =>
    setFolded((f) => {
      const next = new Set(f)
      if (next.has(key)) next.delete(key)
      else next.add(key)
      try {
        localStorage.setItem(FOLDED, JSON.stringify([...next]))
      } catch {
        // Kept until the page closes.
      }
      return next
    })
  const allFolded = days ? days.every((d) => folded.has(d.key)) : false
  const foldAll = () => {
    if (!days) return
    const next = allFolded ? new Set([...folded].filter((k) => !days.some((d) => d.key === k))) : new Set([...folded, ...days.map((d) => d.key)])
    setFolded(next)
    try {
      localStorage.setItem(FOLDED, JSON.stringify([...next]))
    } catch {
      // Kept until the page closes.
    }
  }

  const sortMenu: MenuEntry[] = [
    { heading: 'Order' },
    ...SORTS.map((s) => ({ label: s.label, checked: s.key === sort, onSelect: () => setSort(s.key) })),
  ]

  const narrowMenu = (): MenuEntry[] => {
    const live = (clips ?? []).filter(isLive)
    const go = (f: Filter) => () => navigate(filterPath(f) + query({ q }))
    const n = (f: Filter) => String((clips ?? []).filter((c) => inFilter(c, f, collections)).length)
    const on = (f: Filter) => filterPath(f) === filterPath(filter)
    const shared = n({ kind: 'shared' })
    const gone = n({ kind: 'deleted' })
    return [
      { label: 'All clips', icon: <SquaresFour size={16} weight="fill" />, keys: String(live.length), checked: on({ kind: 'all' }) || undefined, onSelect: go({ kind: 'all' }) },
      shared !== '0' && { label: 'Shared', icon: <LinkSimple size={16} />, keys: shared, onSelect: go({ kind: 'shared' }) },
      gone !== '0' && { label: 'Recently deleted', icon: <Trash size={16} weight="fill" />, keys: gone, onSelect: go({ kind: 'deleted' }) },
      actions.folders.length > 0 && 'sep',
      actions.folders.length > 0 && { heading: 'Games' },
      ...actions.folders.map((name) => ({
        label: name,
        icon: <GameIcon name={name} size={16} />,
        keys: n({ kind: 'folder', name }),
        onSelect: go({ kind: 'folder', name }),
      })),
      'sep',
      { heading: 'Collections' },
      ...actions.collections.map((col) => ({
        label: col.name,
        icon: <FolderSimple size={16} />,
        keys: n({ kind: 'collection', id: col.id }),
        onSelect: go({ kind: 'collection', id: col.id }),
      })),
      { label: 'New collection…', icon: <FolderSimplePlus size={16} />, onSelect: () => actions.newCollection([]) },
    ]
  }

  // The collection shown, if it is one (its menu: rename, delete); no name
  // until it's known.
  const collection = filter.kind === 'collection' ? collections.byId.get(filter.id) : undefined
  const title = filter.kind === 'collection' && !collection ? '' : filterName(filter, collections)
  // One deleted meanwhile (here, on another computer, on the web), or an
  // address that isn't one: all the clips instead.
  useEffect(() => {
    if (filter.kind === 'collection' && store.clips !== undefined && !collections.byId.has(filter.id)) navigate('/', { replace: true })
  }, [filter, collections, store.clips])
  const keepDays = store.config?.deleted_days ?? 30
  const total = inView.length
  const countWords = q.trim() ? `${shown.length} of ${count(total, 'clip')}` : count(total, 'clip')

  const selection = clips?.filter((c) => selected.has(c.id)) ?? []
  const selectionBar = selection.length > 0 && (
    <div className="selection-bar" role="toolbar" aria-label="Picked clips">
      <Button kind="ghost" small icon={<X size={15} weight="bold" />} tip="Deselect" keys="Esc" onClick={() => setSelected(new Set())} />
      <span className="selection-count">{selection.length} selected</span>
      {selection.length < order.length && (
        <Button kind="ghost" small onClick={() => setSelected(new Set(order.filter((c) => c.state === 'ready').map((c) => c.id)))}>
          Select all
        </Button>
      )}
      <span className="selection-sep" />
      {deleted ? (
        <>
          <Button kind="ghost" small icon={<ArrowCounterClockwise size={15} />} onClick={() => void actions.restore([...selected]).then(() => setSelected(new Set()))}>
            Restore
          </Button>
          <Button kind="ghost" small className="danger-text" icon={<Trash size={15} />} onClick={() => actions.forget([...selected])}>
            {selection.length === 1 ? 'Delete now' : `Delete ${selection.length} now`}
          </Button>
        </>
      ) : (
        <>
          {selection.length === 1 && (
            <Button kind="ghost" small onClick={() => actions.rename(selection[0])}>
              Rename
            </Button>
          )}
          <Button
            kind="ghost"
            small
            icon={<FolderSimplePlus size={15} />}
            onClick={(e) => showMenu(actions.collectionMenu([...selected]), spotUnder(e.currentTarget))}
          >
            Add to collection
          </Button>
          {filter.kind === 'collection' && (
            <Button kind="ghost" small onClick={() => void actions.putIn([...selected], filter.id, false).then(() => setSelected(new Set()))}>
              Remove from collection
            </Button>
          )}
          {actions.folders.length > 0 && (
            <Button
              kind="ghost"
              small
              icon={<FolderSimple size={15} />}
              onClick={(e) => showMenu(actions.moveMenu([...selected]), spotUnder(e.currentTarget))}
            >
              Move to
            </Button>
          )}
          <Button
            kind="ghost"
            small
            icon={<DownloadSimple size={15} />}
            onClick={() => actions.download([...selected])}
          >
            Download
          </Button>
          <Button
            kind="ghost"
            small
            className="danger-text"
            icon={<Trash size={15} />}
            onClick={() => {
              const ids = [...selected]
              actions.askDelete(ids, () => setSelected(new Set()))
            }}
          >
            {deleteWord(selection).replace(' clips', '')}
          </Button>
        </>
      )}
    </div>
  )

  const cardFor = (c: CloudClip) => (
    <Card
      key={c.id}
      clip={c}
      href={`/clips/${encodeURIComponent(c.id)}${filter.kind === 'all' ? '' : query({ in: filterPath(filter) })}`}
      selected={selected.has(c.id)}
      selecting={selected.size > 0}
      goesOn={deleted && c.deleted_at ? new Date(Date.parse(c.deleted_at) + keepDays * 86_400_000).toISOString() : undefined}
      onOpen={open(c)}
      onSelect={(e) => {
        e.preventDefault()
        pick(c, e, true)
      }}
      onShare={deleted ? undefined : () => actions.share(c)}
      onMenu={cardMenu(c)}
      dragIds={dragIds(c)}
    />
  )

  return (
    <AppShell title={title}>
      <div className="library">
        {!narrow && clips && (
          <Panel
            ref={searchRef}
            clips={clips}
            current={filter}
            folders={actions.folders}
            collections={collections}
            search={q}
            onSearch={setQuery}
            storage={store.storage}
            onNewCollection={() => actions.newCollection([])}
            onCollectionMenu={(c, at) => showMenu(actions.menuForCollection(c), at)}
          />
        )}
        <div
          className="lib-page"
          ref={scroller}
          onClick={(e) => {
            const on = e.target as HTMLElement
            if (on === e.currentTarget || on.classList.contains('grid') || on.classList.contains('lib-content')) setSelected(new Set())
          }}
        >
          <div className="lib-content" ref={content}>
          {!narrow && clips && <Glass scroller={scroller} content={content} layout={`${viewKey}|${q}|${sort}|${cols}|${[...folded].join(',')}|${shown.map((c) => c.id + (c.has_thumb && c.state === 'ready' ? '' : '-')).join(',')}`} />}
          <header className="lib-head">
            {narrow ? (
              <Button kind="ghost" className="lib-title-btn" trail={<CaretDown size={14} />} onClick={(e) => showMenu(narrowMenu(), spotUnder(e.currentTarget))}>
                {title}
              </Button>
            ) : (
              <h2
                className="lib-title"
                onContextMenu={(e) => {
                  if (!collection) return
                  e.preventDefault()
                  showMenu(actions.menuForCollection(collection), { x: e.clientX, y: e.clientY })
                }}
              >
                {title}
              </h2>
            )}
            {clips && <span className="lib-count tnum">{countWords}</span>}
            <span className="lib-head-end">
              {narrow && (
                <Button kind="ghost" small icon={<MagnifyingGlass size={16} />} tip="Search" onClick={() => setSearching((s) => !s)} />
              )}
              {!deleted && !narrow && (
                <Button kind="ghost" small icon={<ArrowsDownUp size={15} />} onClick={(e) => showMenu(sortMenu, spotUnder(e.currentTarget, true))}>
                  {SORTS.find((s) => s.key === sort)?.label}
                </Button>
              )}
              {!deleted && !narrow && days && days.length > 1 && (
                <Button kind="ghost" small icon={<CaretUpDown size={15} />} onClick={foldAll}>
                  {allFolded ? 'Expand all' : 'Collapse all'}
                </Button>
              )}
              {narrow && !deleted && (
                <Button
                  kind="ghost"
                  small
                  icon={<DotsThree size={18} weight="bold" />}
                  tip="Order"
                  onClick={(e) =>
                    showMenu(
                      [...sortMenu, days && days.length > 1 && 'sep', days && days.length > 1 && { label: allFolded ? 'Expand all' : 'Collapse all', onSelect: foldAll }],
                      spotUnder(e.currentTarget, true),
                    )
                  }
                />
              )}
            </span>
          </header>
          {narrow && (searching || q) && (
            <label className="search wide">
              <MagnifyingGlass size={15} />
              <input
                ref={searchRef}
                type="search"
                placeholder="Search"
                value={q}
                onChange={(e) => setQuery(e.target.value)}
                autoFocus={searching && !q}
                aria-label="Search your clips"
              />
              {q && (
                <button type="button" className="search-clear" onClick={() => setQuery('')} aria-label="Clear the search">
                  <X size={12} weight="bold" />
                </button>
              )}
            </label>
          )}
          {deleted && clips && (
            <p className="lib-intro">Clips stay here for {keepDays} days after they’re deleted, on every computer, then they’re gone for good.</p>
          )}
          {store.error && <p className="error lib-intro">{store.error}</p>}
          {clips === undefined ? (
            <div className="grid" style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }}>
              {Array.from({ length: cols * 2 }, (_, i) => (
                <div key={i} className="card ghost-card">
                  <span className="card-pic" />
                  <span className="ghost-line" />
                  <span className="ghost-line short" />
                </div>
              ))}
            </div>
          ) : shown.length === 0 ? (
            <Empty filter={filter} title={title} q={q} hasAny={(clips ?? []).some(isLive)} onClear={() => setQuery('')} />
          ) : days ? (
            <div>
              {days.map((d, i) => {
                const isFolded = folded.has(d.key)
                return (
                  <section key={d.key} className={i === 0 ? 'day first' : 'day'}>
                    <button type="button" className="day-head" onClick={() => foldDay(d.key)} aria-expanded={!isFolded}>
                      <CaretDown size={13} weight="bold" className={isFolded ? 'folded' : ''} />
                      <span className="day-label">{dayHeading(d.date)}</span>
                      <span className="day-count tnum">{count(d.clips.length, 'clip')}</span>
                    </button>
                    {!isFolded && (
                      <div className="grid" style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }}>
                        {d.clips.map(cardFor)}
                      </div>
                    )}
                  </section>
                )
              })}
            </div>
          ) : (
            <div className="grid flat" style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }}>
              {shown.map(cardFor)}
            </div>
          )}
          {selectionBar}
          </div>
        </div>
      </div>
      <DragGhost />
      {menu.at && <Menu at={menu.at} entries={menuEntries} onClose={menu.close} />}
      {actions.element}
    </AppShell>
  )
}

function Empty({ filter, title, q, hasAny, onClear }: { filter: Filter; title: string; q: string; hasAny: boolean; onClear: () => void }) {
  const store = useStore()
  if (q.trim())
    return (
      <div className="empty">
        <h3>No clips match “{q.trim()}”</h3>
        <p>Try a game’s name or part of a clip’s name.</p>
        <Button onClick={onClear}>Clear search</Button>
      </div>
    )
  if (filter.kind === 'collection')
    return (
      <div className="empty">
        <h3>Nothing in {title} yet</h3>
        <p>Drag clips onto it in the list, or right-click a clip and choose Add to collection.</p>
      </div>
    )
  if (filter.kind === 'shared')
    return (
      <div className="empty">
        <h3>Nothing shared yet</h3>
        <p>Share a clip with a link from its menu: it shows here for as long as it’s shared.</p>
      </div>
    )
  if (filter.kind === 'deleted')
    return (
      <div className="empty">
        <h3>Nothing here</h3>
      </div>
    )
  if (hasAny) return null
  const plan = store.account?.plan
  const ended = !plan && store.storage?.kept_until
  return (
    <div className="empty">
      <img src="/static/glyph.svg" alt="" width={40} height={40} />
      {ended ? (
        <>
          <h3>Your plan has ended</h3>
          <p>Your clips are kept until {new Date(store.storage?.kept_until ?? '').toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' })}. Choose a plan again to keep them.</p>
          <ButtonLink kind="primary" href="/plans">
            See plans
          </ButtonLink>
        </>
      ) : plan ? (
        <>
          <h3>Your clips will show up here</h3>
          <p>HasteClip on your computer backs up every clip you save, and they show up here and on every computer you sign in on.</p>
          <ButtonLink href="https://hasteclip.com/download">Get HasteClip</ButtonLink>
        </>
      ) : (
        <>
          <h3>Your clips, on every computer</h3>
          <p>Plans add cloud storage: every clip you save goes up, plays here and on every computer you sign in on, and frees up room on yours.</p>
          <ButtonLink kind="primary" href="/plans">
            See plans
          </ButtonLink>
        </>
      )}
    </div>
  )
}
