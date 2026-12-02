// What can be done to clips, the same from the library and the player: the
// app's menus (rename, share, collections, move, download, delete) and the
// dialogs they open. Changes show at once; deleting says so with Undo.

import {
  ArrowSquareOut,
  CheckCircle,
  CloudX,
  Copy,
  DownloadSimple,
  FolderSimple,
  FolderSimplePlus,
  LinkSimple,
  LinkSimpleBreak,
  Monitor,
  PencilSimple,
  Play,
  Trash,
  WarningCircle,
} from '@phosphor-icons/react'
import { useMemo, useState } from 'react'
import { said, type CloudClip } from '../api'
import { andList, count } from '../format'
import { navigate, query } from '../router'
import { useStore } from '../store'
import { Button } from '../ui/Button'
import { Dialog } from '../ui/Dialog'
import type { MenuEntry } from '../ui/Menu'
import { useToast } from '../ui/Toast'
import { allHeld, collectionsOf, deleteWord, filterPath, folderOf, gameFolders, isEdited, isLive, keptOn, titleOf, type Collection, type Filter } from './model'

type Dialogs =
  | { kind: 'rename'; clip: CloudClip }
  | { kind: 'collection'; ids: string[] }
  | { kind: 'rename-collection'; collection: Collection }
  | { kind: 'delete-collection'; collection: Collection }
  | { kind: 'share'; clip: CloudClip }
  | { kind: 'forget'; ids: string[] }
  | { kind: 'delete'; ids: string[]; after?: () => void }
  | null

/** Save a file from this site, as a link clicked with "download" would. */
function save(url: string) {
  const a = document.createElement('a')
  a.href = url
  a.download = ''
  document.body.append(a)
  a.click()
  a.remove()
}

export function useClipActions(context?: { filter?: Filter; selecting?: boolean; onSelect?: (ids: string[]) => void }) {
  const store = useStore()
  const toast = useToast()
  const [dialog, setDialog] = useState<Dialogs>(null)
  const live = useMemo(() => (store.clips ?? []).filter(isLive), [store.clips])
  const folders = useMemo(() => gameFolders(live), [live])
  const cols = store.collections
  const collections = cols.list

  const failed = (e: unknown) => toast({ icon: <WarningCircle size={18} weight="fill" />, text: said(e), error: true })

  const moveTo = async (ids: string[], folder: string | null) => {
    try {
      await store.change(ids, () => ({ folder: folder ?? '' }))
      toast({ icon: <FolderSimple size={18} />, text: `Moved to ${folder ?? 'Other'}` })
    } catch (e) {
      failed(e)
    }
  }

  /** Put clips in collection `id`, or take them out (by id: one an older
   *  app said by name goes up by id now). */
  const putIn = async (ids: string[], id: string, add: boolean) => {
    const clips = live.filter((c) => ids.includes(c.id))
    const name = cols.byId.get(id)?.name ?? 'the collection'
    try {
      await store.change(ids, (c) => {
        const now = collectionsOf(c, cols).filter((x) => x !== id)
        return { collections: add ? [...now, id] : now }
      })
      toast({
        icon: add ? <FolderSimplePlus size={18} /> : <FolderSimple size={18} />,
        text: add
          ? clips.length === 1
            ? `Added to ${name}`
            : `Added ${count(clips.length, 'clip')} to ${name}`
          : clips.length === 1
            ? `Removed from ${name}`
            : `Removed ${count(clips.length, 'clip')} from ${name}`,
      })
    } catch (e) {
      failed(e)
    }
  }

  const remove = async (ids: string[]) => {
    const n = ids.length
    try {
      await store.remove(ids)
      toast({
        icon: <Trash size={18} />,
        text: n === 1 ? 'Deleted. It’s in Recently deleted for 30 days' : `Deleted ${count(n, 'clip')}. They’re in Recently deleted for 30 days`,
        action: { label: 'Undo', run: () => void store.restore(ids).catch(failed) },
      })
    } catch (e) {
      failed(e)
    }
  }

  /** Only from the cloud (into Recently deleted): the computers that have
   *  them keep theirs. At once, with no question (they stay in the
   *  library): the toast says what happened, and offers Undo. */
  const removeFromCloud = async (ids: string[]) => {
    const picked = (store.clips ?? []).filter((c) => ids.includes(c.id))
    const on = andList(keptOn(picked))
    const one = ids.length === 1
    const linked = picked.filter((c) => c.link).length
    const links = linked === 0 ? '' : one ? '. Its link stopped working' : linked === 1 ? '. One’s link stopped working' : '. Their links stopped working'
    try {
      await store.removeFromCloud(ids)
      toast({
        icon: <CloudX size={18} />,
        text: one
          ? `Removed from the cloud. It stays on ${on}, and isn’t backed up now${links}`
          : `Removed ${count(ids.length, 'clip')} from the cloud. They stay on ${on}, and aren’t backed up now${links}`,
        action: { label: 'Undo', run: () => void store.restore(ids).catch(failed) },
      })
    } catch (e) {
      failed(e)
    }
  }

  const restore = async (ids: string[]) => {
    try {
      await store.restore(ids)
      toast({ icon: <CheckCircle size={18} />, text: ids.length === 1 ? 'Back in your clips' : `${count(ids.length, 'clip')} back in your clips` })
    } catch (e) {
      failed(e)
    }
  }

  const copyLink = async (clip: CloudClip) => {
    try {
      const url = clip.link ?? (await store.share(clip.id))
      await navigator.clipboard.writeText(url)
      toast({ icon: <LinkSimple size={18} />, text: 'Link copied' })
    } catch (e) {
      failed(e)
    }
  }

  const play = (clip: CloudClip) => {
    const from = context?.filter
    const inPath = from && from.kind !== 'all' ? filterPath(from) : null
    navigate(`/clips/${encodeURIComponent(clip.id)}${query({ in: inPath })}`)
  }

  /** Add to collection ›: each collection (ticked when they're all in it),
   *  then a new one. */
  const collectionMenu = (ids: string[]): MenuEntry[] => {
    const clips = live.filter((c) => ids.includes(c.id))
    const inAll = (id: string) => clips.length > 0 && clips.every((c) => collectionsOf(c, cols).includes(id))
    return [
      ...collections.map((col) => {
        const all = inAll(col.id)
        return { label: col.name, checked: all, onSelect: () => void putIn(ids, col.id, !all) }
      }),
      collections.length > 0 && 'sep',
      { label: 'New collection…', icon: <FolderSimplePlus size={16} />, onSelect: () => setDialog({ kind: 'collection', ids }) },
    ]
  }

  /** Move to ›: the game folders (theirs ticked), then Other. */
  const moveMenu = (ids: string[]): MenuEntry[] => {
    const here = live.filter((c) => ids.includes(c.id)).map(folderOf)
    const sameFolder = here.length && here.every((x) => x === here[0]) ? here[0] : undefined
    return [
      { heading: 'Game folder' },
      ...folders.map((name) => ({
        label: name,
        icon: name === 'Desktop' ? <Monitor size={16} /> : undefined,
        checked: sameFolder === name,
        disabled: sameFolder === name,
        onSelect: () => void moveTo(ids, name),
      })),
      'sep',
      { label: 'Other', checked: sameFolder === null, disabled: sameFolder === null, onSelect: () => void moveTo(ids, null) },
    ]
  }

  /** Save clips to this computer, one after another. */
  const download = (ids: string[]) =>
    ids.forEach((id, i) => window.setTimeout(() => save(`/api/cloud/clips/${encodeURIComponent(id)}/download`), i * 400))

  /** The menu for clips: one (a right-click, the player's ⋯) or several. */
  const menuFor = (ids: string[], opts: { player?: boolean } = {}): MenuEntry[] => {
    const clips = (store.clips ?? []).filter((c) => ids.includes(c.id))
    if (!clips.length) return []
    const n = clips.length
    const one = n === 1 ? clips[0] : null
    const f = context?.filter
    if (clips.every((c) => !isLive(c))) {
      return [
        one && !opts.player && { label: 'Play', icon: <Play size={16} />, onSelect: () => play(one) },
        { label: n === 1 ? 'Restore' : `Restore ${count(n, 'clip')}`, icon: <ArrowSquareOut size={16} />, onSelect: () => void restore(ids) },
        'sep',
        { label: n === 1 ? 'Delete now…' : `Delete ${count(n, 'clip')} now…`, icon: <Trash size={16} />, danger: true, onSelect: () => setDialog({ kind: 'forget', ids }) },
      ]
    }
    const addLabel = n === 1 ? 'Add to collection' : `Add ${count(n, 'clip')} to collection`
    return [
      one && !opts.player && { label: 'Play', icon: <Play size={16} />, onSelect: () => play(one) },
      one && { label: 'Rename…', icon: <PencilSimple size={16} />, keys: 'F2', onSelect: () => setDialog({ kind: 'rename', clip: one }) },
      'sep',
      one && {
        label: 'Share',
        icon: <LinkSimple size={16} />,
        items: one.link
          ? [
              { label: 'Copy link', icon: <Copy size={16} />, onSelect: () => void copyLink(one) },
              { label: 'Shared link…', icon: <LinkSimple size={16} />, onSelect: () => setDialog({ kind: 'share', clip: one }) },
              { label: 'Stop sharing', icon: <LinkSimpleBreak size={16} />, onSelect: () => void unshare(one) },
            ]
          : [
              { label: 'Share with a link…', icon: <LinkSimple size={16} />, onSelect: () => setDialog({ kind: 'share', clip: one }) },
              { label: 'Copy a link', icon: <Copy size={16} />, onSelect: () => void copyLink(one) },
            ],
      },
      { label: addLabel, icon: <FolderSimplePlus size={16} />, items: collectionMenu(ids) },
      f?.kind === 'collection' &&
        cols.byId.has(f.id) && {
          label: n === 1 ? `Remove from ${cols.byId.get(f.id)?.name}` : `Remove ${count(n, 'clip')} from ${cols.byId.get(f.id)?.name}`,
          icon: <FolderSimple size={16} />,
          onSelect: () => void putIn(ids, f.id, false),
        },
      folders.length > 0 && { label: n === 1 ? 'Move to' : `Move ${count(n, 'clip')} to`, icon: <FolderSimple size={16} />, items: moveMenu(ids) },
      'sep',
      {
        label: n === 1 ? 'Download' : `Download ${count(n, 'clip')}`,
        icon: <DownloadSimple size={16} />,
        onSelect: () => download(ids),
      },
      one &&
        isEdited(one) &&
        one.original_size > 0 && {
          label: 'Download the recording',
          icon: <DownloadSimple size={16} />,
          onSelect: () => save(`/api/cloud/clips/${encodeURIComponent(one.id)}/download?recording=1`),
        },
      // Out of the cloud, where computers have them: where they're kept,
      // not a delete.
      allHeld(clips) && {
        label: n === 1 ? 'Remove from cloud' : `Remove ${count(n, 'clip')} from cloud`,
        icon: <CloudX size={16} />,
        onSelect: () => void removeFromCloud(ids),
      },
      context?.onSelect && !opts.player && { label: context.selecting ? 'Deselect' : 'Select', onSelect: () => context.onSelect?.(ids) },
      'sep',
      { label: `${deleteWord(clips)}…`, icon: <Trash size={16} />, keys: 'Del', danger: true, onSelect: () => setDialog({ kind: 'delete', ids }) },
    ]
  }

  /** A collection's own menu (its row's right-click, the heading's), as
   *  the app's. */
  const menuForCollection = (col: Collection): MenuEntry[] => [
    { label: 'Rename collection…', icon: <PencilSimple size={16} />, onSelect: () => setDialog({ kind: 'rename-collection', collection: col }) },
    'sep',
    { label: 'Delete collection…', icon: <Trash size={16} />, danger: true, onSelect: () => setDialog({ kind: 'delete-collection', collection: col }) },
  ]

  const unshare = async (clip: CloudClip) => {
    try {
      await store.unshare(clip.id)
      toast({ icon: <LinkSimpleBreak size={18} />, text: 'Stopped sharing. Its link doesn’t work anymore' })
    } catch (e) {
      failed(e)
    }
  }

  const element = (
    <>
      {dialog?.kind === 'rename' && <RenameDialog clip={dialog.clip} onClose={() => setDialog(null)} onFailed={failed} />}
      {dialog?.kind === 'collection' && (
        <NameDialog
          title="New collection"
          initial=""
          button={dialog.ids.length === 0 ? 'Create' : dialog.ids.length === 1 ? 'Create and add the clip' : `Create and add ${count(dialog.ids.length, 'clip')}`}
          taken={(n) => collections.some((c) => c.name.toLowerCase() === n.toLowerCase())}
          onClose={() => setDialog(null)}
          onName={(name) => {
            const ids = dialog.ids
            store.createCollection(name).then((id) => {
              if (ids.length) void putIn(ids, id, true)
              else navigate(`/collections/${encodeURIComponent(id)}`)
            }, failed)
          }}
        />
      )}
      {dialog?.kind === 'rename-collection' && (
        <NameDialog
          title="Rename collection"
          initial={dialog.collection.name}
          button="Rename"
          taken={(n) => collections.some((c) => c.id !== dialog.collection.id && c.name.toLowerCase() === n.toLowerCase())}
          onClose={() => setDialog(null)}
          onName={(name) => {
            if (name !== dialog.collection.name) store.renameCollection(dialog.collection.id, name).catch(failed)
          }}
        />
      )}
      {dialog?.kind === 'delete-collection' && (
        <Dialog
          title={`Delete “${dialog.collection.name}”?`}
          text="The collection goes away. Its clips stay in your library."
          onClose={() => setDialog(null)}
          onSubmit={() => {
            const col = dialog.collection
            setDialog(null)
            if (context?.filter?.kind === 'collection' && context.filter.id === col.id) navigate('/', { replace: true })
            store.deleteCollection(col.id).catch(failed)
          }}
          buttons={
            <>
              <Button onClick={() => setDialog(null)}>Cancel</Button>
              <Button kind="danger" type="submit">
                Delete collection
              </Button>
            </>
          }
        />
      )}
      {dialog?.kind === 'share' && (
        <ShareDialog clipId={dialog.clip.id} onClose={() => setDialog(null)} onUnshare={(c) => void unshare(c)} onFailed={failed} />
      )}
      {dialog?.kind === 'delete' && (
        <DeleteDialog
          clips={(store.clips ?? []).filter((c) => dialog.ids.includes(c.id))}
          onClose={() => setDialog(null)}
          onDelete={() => {
            const { ids, after } = dialog
            setDialog(null)
            void remove(ids).then(() => after?.())
          }}
        />
      )}
      {dialog?.kind === 'forget' && (
        <Dialog
          title={dialog.ids.length === 1 ? 'Delete it for good?' : `Delete ${count(dialog.ids.length, 'clip')} for good?`}
          text="It can’t be undone: the clip is gone from your cloud storage, and any link to it stops working."
          onClose={() => setDialog(null)}
          onSubmit={() => {
            const ids = dialog.ids
            setDialog(null)
            store.deleteNow(ids).then(
              () => toast({ icon: <Trash size={18} />, text: ids.length === 1 ? 'Deleted for good' : `Deleted ${count(ids.length, 'clip')} for good` }),
              failed,
            )
          }}
          buttons={
            <>
              <Button onClick={() => setDialog(null)}>Cancel</Button>
              <Button kind="danger" type="submit">
                Delete for good
              </Button>
            </>
          }
        />
      )}
    </>
  )

  return {
    element,
    folders,
    collections,
    menuFor,
    collectionMenu,
    moveMenu,
    download,
    play,
    remove,
    removeFromCloud,
    /** "Remove from the cloud?" for these clips (`after`: once they are). */
    /** Remove from the cloud at once (`after`: once it's done). */
    removeFromCloudThen: (ids: string[], after?: () => void) => void removeFromCloud(ids).then(() => after?.()),
    /** "Delete from your library?" for these clips (`after`: once they're deleted). */
    askDelete: (ids: string[], after?: () => void) => setDialog({ kind: 'delete', ids, after }),
    restore,
    moveTo,
    putIn,
    copyLink,
    menuForCollection,
    rename: (clip: CloudClip) => setDialog({ kind: 'rename', clip }),
    share: (clip: CloudClip) => setDialog({ kind: 'share', clip }),
    newCollection: (ids: string[]) => setDialog({ kind: 'collection', ids }),
    forget: (ids: string[]) => setDialog({ kind: 'forget', ids }),
  }
}


function RenameDialog({ clip, onClose, onFailed }: { clip: CloudClip; onClose: () => void; onFailed: (e: unknown) => void }) {
  const store = useStore()
  const [name, setName] = useState(titleOf(clip))
  const [error, setError] = useState('')
  const submit = async () => {
    const title = name.trim()
    if (!title) return setError('Give the clip a name.')
    if (title === titleOf(clip)) return onClose()
    onClose()
    await store.change([clip.id], () => ({ title })).catch(onFailed)
  }
  return (
    <Dialog
      title="Rename clip"
      onClose={onClose}
      onSubmit={() => void submit()}
      buttons={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" type="submit">
            Rename
          </Button>
        </>
      }
    >
      <input
        className="input"
        value={name}
        maxLength={200}
        onChange={(e) => {
          setName(e.target.value)
          setError('')
        }}
        onFocus={(e) => e.currentTarget.select()}
        aria-label="Name"
        spellCheck={false}
      />
      {error && <p className="error">{error}</p>}
    </Dialog>
  )
}

/** A collection's name: a new one's, or a new name (the app's checks). */
function NameDialog({
  title,
  initial,
  button,
  taken,
  onClose,
  onName,
}: {
  title: string
  initial: string
  button: string
  taken: (name: string) => boolean
  onClose: () => void
  onName: (name: string) => void
}) {
  const [name, setName] = useState(initial)
  const [error, setError] = useState('')
  const submit = () => {
    const n = name.split(/\s+/).filter(Boolean).join(' ')
    if (!n) return setError('Give the collection a name.')
    if ([...n].length > 80) return setError('That name is too long.')
    if (taken(n)) return setError('You already have a collection with that name.')
    onClose()
    onName(n)
  }
  return (
    <Dialog
      title={title}
      onClose={onClose}
      onSubmit={submit}
      buttons={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" type="submit">
            {button}
          </Button>
        </>
      }
    >
      <input
        className="input"
        value={name}
        placeholder="Like “Best of the week”"
        maxLength={120}
        onChange={(e) => {
          setName(e.target.value)
          setError('')
        }}
        onFocus={(e) => e.currentTarget.select()}
        aria-label="Name"
      />
      {error && <p className="error">{error}</p>}
    </Dialog>
  )
}

function ShareDialog({
  clipId,
  onClose,
  onUnshare,
  onFailed,
}: {
  clipId: string
  onClose: () => void
  onUnshare: (c: CloudClip) => void
  onFailed: (e: unknown) => void
}) {
  const store = useStore()
  const toast = useToast()
  const clip = store.clips?.find((c) => c.id === clipId)
  const [busy, setBusy] = useState(false)
  if (!clip) return null
  const plan = store.account?.plan
  const lasting = plan ? 'It never stops working while you have a plan.' : 'It keeps working as long as someone watches it every 90 days.'
  const make = async () => {
    setBusy(true)
    try {
      const url = await store.share(clip.id)
      await navigator.clipboard.writeText(url).catch(() => {})
      toast({ icon: <LinkSimple size={18} />, text: 'Link made and copied' })
    } catch (e) {
      onFailed(e)
    } finally {
      setBusy(false)
    }
  }
  const copy = async () => {
    if (!clip.link) return
    await navigator.clipboard.writeText(clip.link).catch(() => {})
    toast({ icon: <LinkSimple size={18} />, text: 'Link copied' })
  }
  const views = clip.link_views ?? 0
  return (
    <Dialog
      title={clip.link ? 'Shared with a link' : 'Share with a link'}
      text={
        clip.link ? (
          <p>
            Anyone with the link can watch {titleOf(clip)}. {views === 0 ? 'Nobody’s watched it yet.' : `Watched ${count(views, 'time')}.`}
          </p>
        ) : (
          <p>Anyone with the link can watch it, without an account. {lasting}</p>
        )
      }
      onClose={onClose}
      width={440}
      buttons={
        clip.link ? (
          <>
            <Button
              kind="ghost"
              icon={<LinkSimpleBreak size={16} />}
              onClick={() => {
                onClose()
                onUnshare(clip)
              }}
              style={{ marginRight: 'auto' }}
            >
              Stop sharing
            </Button>
            <Button onClick={onClose}>Done</Button>
            <Button kind="primary" icon={<Copy size={16} />} onClick={() => void copy()} data-autofocus>
              Copy link
            </Button>
          </>
        ) : (
          <>
            <Button onClick={onClose}>Cancel</Button>
            <Button kind="primary" icon={<LinkSimple size={16} />} onClick={() => void make()} disabled={busy} data-autofocus>
              Make a link
            </Button>
          </>
        )
      }
    >
      {clip.link && (
        <div className="share-link">
          <input className="input tnum" value={clip.link} readOnly onFocus={(e) => e.currentTarget.select()} aria-label="Link" />
          <a className="btn icon-only ghost" href={clip.link} target="_blank" rel="noreferrer" aria-label="Open the link">
            <ArrowSquareOut size={16} />
          </a>
        </div>
      )}
    </Dialog>
  )
}

/** "Delete from your library?": they go from every computer that has them
 *  too (out of sight from here, as Photos and Google Photos ask), into
 *  Recently deleted for 30 days, and links stop. */
function DeleteDialog({ clips, onClose, onDelete }: { clips: CloudClip[]; onClose: () => void; onDelete: () => void }) {
  const n = clips.length
  const shared = clips.filter((c) => c.link).length
  const link = shared === 0 ? '' : n === 1 ? ' Its link stops working too.' : shared === 1 ? ' One of them is shared: that link stops working too.' : ` ${shared} of them are shared: those links stop working too.`
  const title = n === 1 ? titleOf(clips[0]) : ''
  return (
    <Dialog
      title={n === 1 ? 'Delete from your library?' : `Delete ${count(n, 'clip')} from your library?`}
      text={`${n === 1 ? `“${title}” is removed from your library, and from the computers that have it. Recently deleted keeps it` : 'They’re removed from your library, and from the computers that have them. Recently deleted keeps them'} for 30 days.${link}`}
      onClose={onClose}
      onSubmit={onDelete}
      buttons={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="danger" type="submit">
            Delete
          </Button>
        </>
      }
    />
  )
}
