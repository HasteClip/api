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

export const collectionsOf = (c: CloudClip): string[] => c.meta?.collections ?? []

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

/** Every collection's name, A to Z. */
export function collectionNames(clips: CloudClip[]): string[] {
  const seen = new Map<string, string>()
  for (const c of clips) for (const n of collectionsOf(c)) if (!seen.has(n.toLowerCase())) seen.set(n.toLowerCase(), n)
  return [...seen.values()].sort(byName)
}

export type Filter =
  | { kind: 'all' }
  | { kind: 'shared' }
  | { kind: 'deleted' }
  | { kind: 'folder'; name: string }
  | { kind: 'other' }
  | { kind: 'collection'; name: string }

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
      return `/collections/${encodeURIComponent(f.name)}`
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
  if (collection) return { kind: 'collection', name: collection }
  return null
}

/** What the filter's called, as the heading says. */
export function filterName(f: Filter): string {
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
    case 'collection':
      return f.name
  }
}

export function inFilter(c: CloudClip, f: Filter): boolean {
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
      return collectionsOf(c).some((n) => n.toLowerCase() === f.name.toLowerCase())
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

export type Pin = { t: number; kind: 'kill' | 'marker'; label: string }

/** A clip's moments, in its own time: the kills (counted back from the end
 *  of the recording) and your markers. None for an edit yet: they're in the
 *  recording's time, and the list doesn't say how the edit maps it. */
export function pinsOf(c: CloudClip): Pin[] {
  if (isEdited(c)) return []
  const length = c.duration_ms / 1000
  const kills: Pin[] = (c.meta?.moments?.kills ?? [])
    .map(([before, label]) => ({ t: length - before, kind: 'kill' as const, label: label || 'Kill' }))
    .filter((p) => p.t >= 0 && p.t <= length)
  const markers: Pin[] = (c.meta?.moments?.markers ?? [])
    .filter((t) => t >= 0 && t <= length)
    .map((t) => ({ t, kind: 'marker' as const, label: 'Your marker' }))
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
