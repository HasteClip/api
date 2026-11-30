import { describe, expect, it } from 'vitest'
import { rulerLabel, rulerStep, stripCount } from './Timeline'

describe('the ruler', () => {
  it('puts its times at least 70 px apart, as the app’s', () => {
    // A minute over 880 px: 14.7 px a second, so every 5 s (73 px).
    expect(rulerStep(60, 880)).toBe(5)
    expect(rulerStep(60, 400)).toBe(15)
    expect(rulerStep(2, 880)).toBe(0.25)
    expect(rulerStep(3600, 300)).toBe(1200)
  })

  it('writes times as the app does', () => {
    expect(rulerLabel(65, 5)).toBe('1:05')
    expect(rulerLabel(1.5, 0.25)).toBe('0:01.50')
    expect(rulerLabel(61.25, 0.5)).toBe('1:01.25')
  })
})

describe('the filmstrip', () => {
  it('has places no wider than a picture at the lane’s height', () => {
    // 16:9 at 56 px is 99.6 px: 880 px takes 9 places of 97.8 px.
    expect(stripCount(880, 16 / 9)).toBe(9)
    expect(stripCount(880, 1.54)).toBe(11)
    expect(stripCount(50, 16 / 9)).toBe(1)
  })
})
