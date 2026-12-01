import { describe, expect, it } from 'vitest'
import { dropKey, parseDrop, type DropOn } from './drag'

describe('where clips can be dropped', () => {
  it('round-trips each place through its data-drop', () => {
    const places: DropOn[] = [{ kind: 'folder', name: 'Warhammer 40,000: Space Marine 2' }, { kind: 'other' }, { kind: 'collection', id: 'ab12' }, { kind: 'new' }]
    for (const p of places) expect(parseDrop(dropKey(p))).toEqual(p)
  })

  it('takes nothing it doesn’t know', () => {
    expect(parseDrop('')).toBeNull()
    expect(parseDrop('shared')).toBeNull()
    expect(parseDrop('game:x')).toBeNull()
  })
})
