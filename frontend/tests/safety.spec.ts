import { describe, expect, it } from 'vitest'
import { httpUrl } from '../src/api/dataset.ts'
import { toCsv } from '../src/lib/csv.ts'

describe('toCsv', () => {
  it('keeps numbers and marks formula cells as text', () => {
    expect(toCsv([[-0.5, '+1e3', 'Vbil+', null]])).toBe('-0.5,+1e3,Vbil+,\n')
    expect(toCsv([['=1+1', '@SUM(A1)', '-2+cmd|x', '+a,b']])).toBe(
      `'=1+1,'@SUM(A1),'-2+cmd|x,"'+a,b"\n`
    )
  })
})

describe('httpUrl', () => {
  it('keeps http(s) links only', () => {
    expect(httpUrl('https://doi.org/10.1/x')).toBe('https://doi.org/10.1/x')
    expect(httpUrl('HTTP://example.org')).toBe('HTTP://example.org')
    expect(httpUrl('javascript:alert(1)')).toBeNull()
    expect(httpUrl(' data:text/html,x')).toBeNull()
    expect(httpUrl(null)).toBeNull()
  })
})
