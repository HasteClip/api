// The library as the desktop app shows it: clips' titles worked out from
// their files, game folders and collections from their details, and what a
// filter, a search and a sort show. Kept free of React, and tested.

import type { CloudClip } from '../api'
import { dayKey } from '../format'

/** A clip's title as the app's card shows it, from its file's name:
 *  `clip_2026-10-01_14-51-01` is "14:51:01", `recording_…` "Recording
 *  14:51:01", with what happened in the game ("clip_… - 3 kills on Mirage")
 *  first; a renamed clip's file is its name. (`clips.rs`, `title_for_stem`.) */
export function titleForStem(stem: string): string {
  const kinds: [string, string][] = [
    ['clip_', ''],
    ['recording_', 'Recording '],
    ['screenshot_', 'Screenshot '],
  ]
  const found = kinds.find(([p]) => stem.startsWith(p))
  if (!found) return stem
  const [prefix, kind] = found
  const rest = stem.slice(prefix.length)
  const m = /^(\d{4})-(\d{2})-(\d{2})_(\d{2})-(\d{2})-(\d{2})/.exec(rest)
  if (!m) return stem
  const time = `${m[4]}:${m[5]}:${m[6]}`
  const suffix = rest.slice(19).trim()
  if (suffix.startsWith('- ')) return `${suffix.slice(2)} · ${kind}${time}`
  return suffix ? `${kind}${time} ${suffix}` : `${kind}${time}`
}

/** A clip's file name for a new title, as the server (and the app) name it:
 *  its time kept (`clip_2026-11-30_10-00-00 - Ace.mp4`), the title after it;
 *  characters no file name can have left out. (`file_for_title`.) */
export function fileForTitle(file: string, title: string): string {
  const name = title.replace(/[/\\:*?"<>|\p{Cc}]/gu, '').trim().replace(/\.+$/, '')
  const dot = file.lastIndexOf('.')
  const [stem, ext] = dot > 0 ? [file.slice(0, dot), file.slice(dot + 1)] : [file, 'mp4']
  const stamp = ['clip_', 'recording_', 'screenshot_']
    .map((p) => (stem.startsWith(p) && /^\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}/.test(stem.slice(p.length)) ? p + stem.slice(p.length, p.length + 19) : null))
    .find(Boolean)
  if (stamp) return name ? `${stamp} - ${name}.${ext}` : `${stamp}.${ext}`
  return name ? `${name}.${ext}` : file
}

/** What a clip is called, as on the app's card. */
export function titleOf(c: CloudClip): string {
  const file = c.meta?.file?.split(/[/\\]/).pop()
  if (file) {
    const stem = file.replace(/\.[^.]+$/, '')
    if (stem) return titleForStem(stem)
  }
  return c.meta?.title || c.title || 'Clip'
}

/** Its game folder in the library, or `null` for none ("Other"). */
export const folderOf = (c: CloudClip): string | null => c.meta?.folder?.trim() || null

/** A collection: its id and name. */
export type Collection = { id: string; name: string }

/** The account's collections, A to Z, found by id and by name. */
export type Collections = { list: Collection[]; byId: Map<string, Collection>; byName: Map<string, Collection> }

export function collectionsIndex(list: Collection[]): Collections {
  const sorted = [...list].sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }))
  return { list: sorted, byId: new Map(sorted.map((c) => [c.id, c])), byName: new Map(sorted.map((c) => [c.name.toLowerCase(), c])) }
}

export const NO_COLLECTIONS: Collections = collectionsIndex([])

/** The collections a clip is in, by id: its details say them by id (or by
 *  name, if an older app sent it up); one that's gone isn't one. */
export function collectionsOf(c: CloudClip, cols: Collections): string[] {
  const out: string[] = []
  for (const e of c.meta?.collections ?? []) {
    const id = cols.byId.has(e) ? e : cols.byName.get(e.toLowerCase())?.id
    if (id && !out.includes(id)) out.push(id)
  }
  return out
}

/** It's an edit: its kills and markers are in the time of the recording it
 *  was cut from (which the list doesn't say how to map yet). */
export const isEdited = (c: CloudClip) => Boolean(c.meta?.edit_id) || c.has_original

export const isLive = (c: CloudClip) => !c.deleted_at

const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base' })

/** The game folders, as the app lists them: A to Z, then Desktop. */
export function gameFolders(clips: CloudClip[]): string[] {
  const names = new Set<string>()
  for (const c of clips) {
    const f = folderOf(c)
    if (f) names.add(f)
  }
  const list = [...names].filter((n) => n !== 'Desktop').sort(byName)
  if (names.has('Desktop')) list.push('Desktop')
  return list
}

export type Filter =
  | { kind: 'all' }
  | { kind: 'shared' }
  | { kind: 'deleted' }
  | { kind: 'folder'; name: string }
  | { kind: 'other' }
  | { kind: 'collection'; id: string }

/** A filter's address. */
export function filterPath(f: Filter): string {
  switch (f.kind) {
    case 'all':
      return '/'
    case 'shared':
      return '/shared'
    case 'deleted':
      return '/deleted'
    case 'other':
      return '/other'
    case 'folder':
      return `/games/${encodeURIComponent(f.name)}`
    case 'collection':
      return `/collections/${encodeURIComponent(f.id)}`
  }
}

/** The filter an address is, if it's one. */
export function filterOf(path: string): Filter | null {
  if (path === '/') return { kind: 'all' }
  if (path === '/shared') return { kind: 'shared' }
  if (path === '/deleted') return { kind: 'deleted' }
  if (path === '/other') return { kind: 'other' }
  const part = (prefix: string) => {
    if (!path.startsWith(prefix)) return null
    try {
      const name = decodeURIComponent(path.slice(prefix.length))
      return name && !name.includes('/') ? name : null
    } catch {
      return null
    }
  }
  const folder = part('/games/')
  if (folder) return { kind: 'folder', name: folder }
  const collection = part('/collections/')
  if (collection) return { kind: 'collection', id: collection }
  return null
}

/** What the filter's called, as the heading says. */
export function filterName(f: Filter, cols: Collections = NO_COLLECTIONS): string {
  switch (f.kind) {
    case 'all':
      return 'All clips'
    case 'shared':
      return 'Shared'
    case 'deleted':
      return 'Recently deleted'
    case 'other':
      return 'Other'
    case 'folder':
      return f.name
    case 'collection':
      return cols.byId.get(f.id)?.name ?? 'Collection'
  }
}

export function inFilter(c: CloudClip, f: Filter, cols: Collections = NO_COLLECTIONS): boolean {
  if (f.kind === 'deleted') return !isLive(c) && c.state === 'ready'
  if (!isLive(c)) return false
  switch (f.kind) {
    case 'all':
      return true
    case 'shared':
      return c.link !== null
    case 'other':
      return folderOf(c) === null
    case 'folder':
      return folderOf(c) === f.name
    case 'collection':
      return collectionsOf(c, cols).includes(f.id)
  }
}

/** A search, as the app's: part of the title as shown, or of the game
 *  folder's name, any case. */
export function matchesSearch(c: CloudClip, q: string): boolean {
  const needle = q.trim().toLowerCase()
  if (!needle) return true
  return titleOf(c).toLowerCase().includes(needle) || (folderOf(c) ?? 'other').toLowerCase().includes(needle)
}

export type Sort = 'newest' | 'oldest' | 'longest' | 'largest'

export const SORTS: { key: Sort; label: string }[] = [
  { key: 'newest', label: 'Newest first' },
  { key: 'oldest', label: 'Oldest first' },
  { key: 'longest', label: 'Longest first' },
  { key: 'largest', label: 'Largest first' },
]

export const sortOf = (v: string | null): Sort => (SORTS.some((s) => s.key === v) ? (v as Sort) : 'newest')

const when = (c: CloudClip) => (c.recorded_at ? Date.parse(c.recorded_at) : 0)

export function sorted(clips: CloudClip[], sort: Sort): CloudClip[] {
  const list = [...clips]
  switch (sort) {
    case 'newest':
      return list.sort((a, b) => when(b) - when(a))
    case 'oldest':
      return list.sort((a, b) => when(a) - when(b))
    case 'longest':
      return list.sort((a, b) => b.duration_ms - a.duration_ms || when(b) - when(a))
    case 'largest':
      return list.sort((a, b) => b.size - a.size || when(b) - when(a))
  }
}

/** Newest and oldest group by day, as the app's library does; the others
 *  are one list. */
export const groupsByDay = (sort: Sort) => sort === 'newest' || sort === 'oldest'

export type Day = { key: string; date: Date; clips: CloudClip[] }

/** Clips (in order) grouped by the local day they were recorded. */
export function byDay(clips: CloudClip[]): Day[] {
  const days: Day[] = []
  for (const c of clips) {
    const d = c.recorded_at ? new Date(c.recorded_at) : new Date(0)
    const key = dayKey(d)
    const last = days[days.length - 1]
    if (last?.key === key) last.clips.push(c)
    else days.push({ key, date: d, clips: [c] })
  }
  return days
}

/** A moment on a clip: where it is in the clip (`t`), and in the recording
 *  (`at`, as it's kept). */
export type Pin = { t: number; at: number; kind: 'kill' | 'marker'; label: string }

export type Parts = [number, number][]

/** Where `t` seconds of the recording is in a clip made of `parts` of it, if
 *  it's kept (`media::output_time`). */
export function outputTime(parts: Parts, t: number): number | null {
  let at = 0
  for (let i = 0; i < parts.length; i++) {
    const [a, b] = parts[i]
    if (t >= a - 1e-9 && (t < b || (i + 1 === parts.length && t <= b + 1e-9))) return at + Math.max(t - a, 0)
    at += b - a
  }
  return null
}

/** The recording's time at `t` seconds into a clip made of `parts` of it
 *  (`media::source_time`). */
export function sourceTime(parts: Parts, t: number): number {
  let at = 0
  for (const [a, b] of parts) {
    if (t < at + (b - a)) return a + Math.max(t - at, 0)
    at += b - a
  }
  return parts.length ? parts[parts.length - 1][1] : t
}

/** How a clip's moments map onto it: an edit's parts and the recording's
 *  length, or the whole clip. `null`: an edit whose details don't say (sent
 *  up by an older version of the app). */
export function spanOf(c: CloudClip): { parts: Parts; recording: number } | null {
  const e = c.meta?.edit
  if (e && e.parts?.length && e.recording > 0) return { parts: e.parts, recording: e.recording }
  if (isEdited(c)) return null
  const length = c.duration_ms / 1000
  return { parts: [[0, length]], recording: length }
}

/** A clip's moments, in its own time: the kills (counted back from the end
 *  of the recording) and your markers, through its edit if it has one;
 *  what the edit cut out isn't there. */
export function pinsOf(c: CloudClip): Pin[] {
  const span = spanOf(c)
  if (!span) return []
  const pin = (at: number, kind: Pin['kind'], label: string): Pin[] => {
    const t = outputTime(span.parts, at)
    return t === null ? [] : [{ t, at, kind, label }]
  }
  const kills = (c.meta?.moments?.kills ?? []).flatMap(([before, label]) => pin(span.recording - before, 'kill', label || 'Kill'))
  const markers = (c.meta?.moments?.markers ?? []).flatMap((at) => pin(at, 'marker', 'Your marker'))
  return [...kills, ...markers].sort((a, b) => a.t - b.t)
}

/** The newest version of a clip someone has an old address of. */
export function newestVersion(clips: CloudClip[], id: string): CloudClip | undefined {
  let current = clips.find((c) => c.id === id)
  if (current) return current
  let seen = id
  for (let i = 0; i < 20; i++) {
    const next = clips.find((c) => c.replaced.includes(seen))
    if (!next) break
    current = next
    seen = next.id
  }
  return current
}

/** The account's computers that have these clips, by name, A to Z. */
export function keptOn(clips: CloudClip[]): string[] {
  return [...new Set(clips.flatMap((c) => c.held_on))].sort((a, b) => a.localeCompare(b))
}

/** Whether every one of these clips is on one of the account's computers
 *  too (deleted from the cloud, it stays there). */
export const allHeld = (clips: CloudClip[]) => clips.length > 0 && clips.every((c) => c.held_on.length > 0)

/** What deleting these clips says: "Delete" (from the library everywhere,
 *  as in Photos and OneDrive), with how many. Taking them out of the cloud
 *  only, where computers have them, is "Remove from cloud", not a delete. */
export function deleteWord(clips: CloudClip[]): string {
  const n = clips.length
  return n === 1 ? 'Delete' : `Delete ${n} clips`
}
