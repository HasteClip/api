import { describe, expect, it } from 'vitest'
import type { CloudClip } from '../api'
import {
  byDay,
  collectionsIndex,
  collectionsOf,
  fileForTitle,
  filterOf,
  filterPath,
  gameFolders,
  inFilter,
  matchesSearch,
  newestVersion,
  outputTime,
  pinsOf,
  sourceTime,
  sorted,
  titleForStem,
  titleOf,
  allHeld,
  deleteWord,
  keptOn,
  type Filter,
} from './model'

function clip(over: Partial<CloudClip> & { file?: string; folder?: string | null; collections?: string[] } = {}): CloudClip {
  const { file, folder, collections, ...rest } = over
  return {
    id: 'c1',
    state: 'ready',
    title: 'Ace on Mirage',
    game: 'CS2',
    recorded_at: '2026-11-30T14:51:01Z',
    duration_ms: 30_000,
    width: 1920,
    height: 1080,
    size: 100,
    original_size: 0,
    has_original: false,
    replaced: [],
    has_web: false,
    has_thumb: true,
    has_wave: false,
    deleted_at: null,
    deleted_everywhere: true,
    held_on: [],
    meta_version: 0,
    link: null,
    link_views: null,
    meta: { file: file ?? 'clip_2026-11-30_14-51-01.mp4', folder: folder === undefined ? 'CS2' : folder, collections: collections ?? [] },
    ...rest,
  }
}

describe('titles', () => {
  it('reads the app’s file names as its cards do', () => {
    expect(titleForStem('clip_2026-10-01_14-51-01')).toBe('14:51:01')
    expect(titleForStem('recording_2026-10-01_14-51-01')).toBe('Recording 14:51:01')
    expect(titleForStem('clip_2026-10-01_14-51-01 - 3 kills on Mirage')).toBe('3 kills on Mirage · 14:51:01')
    expect(titleForStem('My best clutch')).toBe('My best clutch')
    expect(titleForStem('clip_not-a-time')).toBe('clip_not-a-time')
  })

  it('names a renamed clip’s file as the server does', () => {
    expect(fileForTitle('clip_2026-11-30_10-00-00 - Ace.mp4', 'Clutch: 1v3')).toBe('clip_2026-11-30_10-00-00 - Clutch 1v3.mp4')
    expect(fileForTitle('clip_2026-11-30_10-00-00.mp4', ' ')).toBe('clip_2026-11-30_10-00-00.mp4')
    expect(fileForTitle('Old name.mp4', 'New name.')).toBe('New name.mp4')
    expect(titleOf(clip({ file: fileForTitle('clip_2026-11-30_10-00-00.mp4', 'Ace') }))).toBe('Ace · 10:00:00')
  })

  it('falls back to the title the server has', () => {
    expect(titleOf(clip({ file: 'Renamed.mp4' }))).toBe('Renamed')
    expect(titleOf({ ...clip(), meta: null })).toBe('Ace on Mirage')
  })
})

describe('the panel', () => {
  it('lists game folders A to Z, then Desktop', () => {
    const clips = [clip({ folder: 'osu!' }), clip({ folder: 'Desktop' }), clip({ folder: 'apex Legends' }), clip({ folder: null })]
    expect(gameFolders(clips)).toEqual(['apex Legends', 'osu!', 'Desktop'])
  })

  it('reads a clip’s collections by id, or by name from an older app', () => {
    const cols = collectionsIndex([
      { id: 'b1', name: 'Best' },
      { id: 'a1', name: 'Aces' },
    ])
    expect(cols.list.map((c) => c.name)).toEqual(['Aces', 'Best'])
    // An id, a name (any case), and one that's gone.
    expect(collectionsOf(clip({ collections: ['a1', 'best', 'gone0000000000000000000000000000'] }), cols)).toEqual(['a1', 'b1'])
  })
})

describe('filters', () => {
  const cols = collectionsIndex([{ id: 'b1', name: 'Best' }])
  const live = clip({ collections: ['b1'], link: 'https://x/1' })
  const gone = clip({ id: 'c2', deleted_at: '2026-11-30T15:00:00Z' })
  const loose = clip({ id: 'c3', folder: null })

  it('show what the app’s would', () => {
    const shows = (f: Filter) => [live, gone, loose].filter((c) => inFilter(c, f, cols)).map((c) => c.id)
    expect(shows({ kind: 'all' })).toEqual(['c1', 'c3'])
    expect(shows({ kind: 'deleted' })).toEqual(['c2'])
    expect(shows({ kind: 'shared' })).toEqual(['c1'])
    expect(shows({ kind: 'other' })).toEqual(['c3'])
    expect(shows({ kind: 'folder', name: 'CS2' })).toEqual(['c1'])
    expect(shows({ kind: 'collection', id: 'b1' })).toEqual(['c1'])
  })

  it('have addresses that come back as themselves', () => {
    const all: Filter[] = [
      { kind: 'all' },
      { kind: 'shared' },
      { kind: 'deleted' },
      { kind: 'other' },
      { kind: 'folder', name: 'Counter-Strike 2' },
      { kind: 'collection', id: '0123456789abcdef0123456789abcdef' },
    ]
    for (const f of all) expect(filterOf(filterPath(f))).toEqual(f)
    expect(filterOf('/clips/abc')).toBeNull()
  })

  it('search the title and the folder, any case', () => {
    const c = clip({ file: 'clip_2026-10-01_14-51-01 - 3 kills on Mirage.mp4' })
    expect(matchesSearch(c, 'MIRAGE')).toBe(true)
    expect(matchesSearch(c, 'cs2')).toBe(true)
    expect(matchesSearch(c, 'inferno')).toBe(false)
    expect(matchesSearch(clip({ folder: null }), 'other')).toBe(true)
  })
})

describe('order', () => {
  const a = clip({ id: 'a', recorded_at: '2026-11-29T10:00:00Z', duration_ms: 5000, size: 900 })
  const b = clip({ id: 'b', recorded_at: '2026-11-30T09:00:00Z', duration_ms: 9000, size: 100 })
  const c = clip({ id: 'c', recorded_at: '2026-11-30T12:00:00Z', duration_ms: 1000, size: 500 })

  it('sorts four ways', () => {
    const ids = (l: CloudClip[]) => l.map((x) => x.id).join('')
    expect(ids(sorted([a, b, c], 'newest'))).toBe('cba')
    expect(ids(sorted([a, b, c], 'oldest'))).toBe('abc')
    expect(ids(sorted([a, b, c], 'longest'))).toBe('bac')
    expect(ids(sorted([a, b, c], 'largest'))).toBe('acb')
  })

  it('groups by the day recorded', () => {
    const days = byDay(sorted([a, b, c], 'newest'))
    expect(days.map((d) => d.clips.map((x) => x.id).join(''))).toEqual(['cb', 'a'])
  })
})

describe('pins', () => {
  it('count kills back from the end', () => {
    const c = clip()
    c.meta = { ...c.meta, moments: { kills: [[5, 'Headshot']], markers: [2, 99] } }
    expect(pinsOf(c)).toEqual([
      { t: 2, at: 2, kind: 'marker', label: 'Your marker' },
      { t: 25, at: 25, kind: 'kill', label: 'Headshot' },
    ])
  })

  it('go through an edit: what it cut out isn’t there', () => {
    // Kept 2 to 5 s and 8 to 9 s of a 12 s recording: a 4 s clip.
    const c = clip({ duration_ms: 4000 })
    c.meta = { ...c.meta, edit_id: 'e1', edit: { parts: [[2, 5], [8, 9]], recording: 12 }, moments: { kills: [[3.5, 'Kill']], markers: [4, 6] } }
    expect(pinsOf(c)).toEqual([
      { t: 2, at: 4, kind: 'marker', label: 'Your marker' },
      { t: 3.5, at: 8.5, kind: 'kill', label: 'Kill' },
    ])
    // An edit whose details don't say how: none rather than wrong ones.
    expect(pinsOf({ ...c, meta: { ...c.meta, edit: null } })).toEqual([])
  })

  it('map between the clip and the recording both ways', () => {
    const parts: [number, number][] = [[2, 5], [8, 9]]
    expect(outputTime(parts, 6)).toBeNull()
    for (const t of [0, 1.5, 3, 3.9]) expect(outputTime(parts, sourceTime(parts, t))).toBeCloseTo(t)
  })
})

describe('old addresses', () => {
  it('follow a clip to its newest version', () => {
    const v1 = clip({ id: 'v1' })
    const v3 = clip({ id: 'v3', replaced: ['v2'] })
    const v2gone = clip({ id: 'v2x', replaced: ['v1'] })
    expect(newestVersion([v1], 'v1')?.id).toBe('v1')
    expect(newestVersion([v3, { ...v2gone, id: 'v2' }], 'v1')?.id).toBe('v3')
    expect(newestVersion([v3], 'nope')).toBeUndefined()
  })
})

describe('deleting from the cloud or everywhere', () => {
  it('says everywhere when a computer has it too, and where it stays', () => {
    const mac = clip({ id: 'a', held_on: ['MacBook Pro'] })
    const both = clip({ id: 'b', held_on: ['Gaming PC', 'MacBook Pro'] })
    const cloudOnly = clip({ id: 'c' })
    expect(deleteWord([mac])).toBe('Delete everywhere')
    expect(deleteWord([cloudOnly])).toBe('Delete')
    expect(deleteWord([mac, cloudOnly])).toBe('Delete 2 clips everywhere')
    expect(allHeld([mac, both])).toBe(true)
    expect(allHeld([mac, cloudOnly])).toBe(false)
    expect(keptOn([mac, both])).toEqual(['Gaming PC', 'MacBook Pro'])
  })
})
