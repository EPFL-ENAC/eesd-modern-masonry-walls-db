import { cpSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { parseCsv } from '../src/lib/csv.ts'
import { counts, derive, medianIqr, display, type Row } from '../src/lib/derive.ts'
import { convert } from '../scripts/convert-data.ts'
import specimens from '../src/assets/data/specimens.json'
import fields from '../src/assets/data/fields.json'
import references from '../src/assets/data/references.json'
import meta from '../src/assets/data/meta.json'
import summary from './fixtures/summary.json'
import { rows20260924 as rows } from './fixtures/rows-2026-09-24.ts'

const fixture = (name: string) => new URL(`./fixtures/${name}`, import.meta.url)

describe('derive() against build_charts.py', () => {
  const [header, ...oracle] = parseCsv(readFileSync(fixture('derived_specimens.csv'), 'utf8'))
  // ALR was an assumption the dataset owners replaced by σ₀ (open question 1).
  // specimen/reference come from the old cp1252 export, which lost ć, Ž, ’.
  // bin_H0_H splits the handoff's '≤ 0.5' into '< 0.5' and '= 0.5' (requested 2026-10-23).
  // N is checked against id by the test below.
  const skip = new Set(['N', 'ALR', 'bin_ALR', 'specimen', 'reference', 'bin_H0_H'])

  it('has one row per specimen, in order', () => {
    expect(rows.map((r) => r.id)).toEqual(oracle.map((o) => Number(o[0])))
  })

  for (const [i, col] of header!.entries()) {
    if (skip.has(col)) continue
    it(`matches column ${col}`, () => {
      for (const [j, o] of oracle.entries()) {
        const want = o[i]!
        const got = rows[j]![col as keyof Row]
        if (typeof got === 'number') {
          if (want === '') expect(got, `N ${rows[j]!.id}`).toBeNaN()
          else expect(got, `N ${rows[j]!.id}`).toBeCloseTo(Number(want), 9)
        } else expect(got ?? '', `N ${rows[j]!.id}`).toBe(want)
      }
    })
  }

  it('matches specimen and reference up to the lost characters', () => {
    const ascii = (s: string) => s.replace(/[^\x20-\x7e]/g, '?')
    for (const [j, o] of oracle.entries()) {
      expect(ascii(rows[j]!.specimen)).toBe(ascii(o[1]!))
      expect(ascii(rows[j]!.reference)).toBe(ascii(o[2]!))
    }
  })
})

describe('summary.json', () => {
  it('has the donut counts', () => {
    expect(rows.length).toBe(summary.total)
    for (const key of ['unit_type', 'fm_group', 'bin_H'] as const)
      expect(Object.fromEntries(counts(rows, key))).toEqual(summary.donuts[key])
  })

  it('bins H₀/H with 0.5 and 1.0 apart', () => {
    expect(counts(rows, 'bin_H0_H')).toEqual([
      ['= 0.5', summary.donuts.bin_H0_H['≤ 0.5']],
      ['0.5–1.0', summary.donuts.bin_H0_H['0.5–1.0']],
      ['= 1.0', summary.donuts.bin_H0_H['1.0']],
      ['> 1.0', summary.donuts.bin_H0_H['> 1.0']],
      ['n/a', summary.donuts.bin_H0_H['n/a']]
    ])
    const bin = (v: string) => derive({ id: 0, values: { 'H0/H': v }, files: [] }).bin_H0_H
    expect(['0.4', '0.5', '0.75', '1', '1.5', ''].map(bin)).toEqual([
      '< 0.5',
      '= 0.5',
      '0.5–1.0',
      '= 1.0',
      '> 1.0',
      'n/a'
    ])
  })

  it('bins σ₀ in place of ALR', () => {
    expect(counts(rows, 'bin_sigma0')).toEqual([
      ['< 0.5', 39],
      ['0.5–1.0', 79],
      ['1.0–1.5', 64],
      ['≥ 1.5', 16]
    ])
  })

  it('has the HC data-visuals example', () => {
    const ex = summary.data_visuals_example
    const hc = rows.filter((r) => r.unit_type === ex.filter.unit_type)
    expect(hc.length).toBe(ex.n)
    for (const key of ['drift_peak', 'drift_u'] as const) {
      const got = medianIqr(hc.map((r) => r[key]))!
      expect(got.n).toBe(ex[key].n)
      for (const s of ['median', 'q1', 'q3'] as const)
        expect(Math.abs(got[s] - ex[key][s])).toBeLessThanOrEqual(5e-4)
    }
    expect(Object.fromEntries(counts(hc, 'fm_group'))).toEqual(ex.fm_group_counts)
  })
})

describe('committed JSON', () => {
  it('is what `npm run convert` writes today', () => {
    const fresh = convert(new URL('../public/data', import.meta.url).pathname)
    expect(JSON.parse(JSON.stringify(fresh))).toEqual({ specimens, fields, references, meta })
  })

  it('rejects a CSV exported without its UTF-8 BOM (Windows Excel needs it)', () => {
    const dir = mkdtempSync(join(tmpdir(), 'mmdb-'))
    // CSVs and folders only: the BOM check comes before any file lookup.
    cpSync(new URL('../public/data', import.meta.url).pathname, dir, {
      recursive: true,
      filter: (src) => !/\.jpe?g$/i.test(src)
    })
    const path = join(dir, 'ModernMasonryDatabase_EIA_Fields.csv')
    writeFileSync(path, readFileSync(path, 'utf8').replace(/^\uFEFF/, ''))
    expect(() => convert(dir)).toThrow(/no UTF-8 BOM/)
  })

  it('rejects a row without N_id and skips .bib @comment blocks', () => {
    const dir = mkdtempSync(join(tmpdir(), 'mmdb-'))
    cpSync(new URL('../public/data', import.meta.url).pathname, dir, {
      recursive: true,
      filter: (src) => !/\.jpe?g$/i.test(src)
    })
    const bib = join(dir, '01_references/ModernMasonryDatabase_EIA_References.bib')
    writeFileSync(
      bib,
      readFileSync(bib, 'utf8') + '\n@Comment{jabref-meta: databaseType:bibtex;}\n'
    )
    const db = join(dir, 'ModernMasonryDatabase_EIA_Database.csv')
    const csv = readFileSync(db, 'utf8')
    writeFileSync(db, csv.replace(/^1,Magenes/m, ',Magenes'))
    expect(() => convert(dir)).toThrow(/specimen CS01 has N_id = null/)
    writeFileSync(db, csv)
    // The copy has no photos, so convert stops at the photo check, past the .bib.
    expect(() => convert(dir)).not.toThrow(/\.bib/)
  })

  it('accepts a specimen with an empty Reference, not an unknown one', () => {
    const dir = mkdtempSync(join(tmpdir(), 'mmdb-'))
    cpSync(new URL('../public/data', import.meta.url).pathname, dir, {
      recursive: true,
      filter: (src) => !/\.jpe?g$/i.test(src)
    })
    const db = join(dir, 'ModernMasonryDatabase_EIA_Database.csv')
    const csv = readFileSync(db, 'utf8')
    writeFileSync(db, csv.replace(/^1,Magenes et al\. \(2008\),/m, '1,,'))
    // The copy has no photos, so convert stops at a photo check, past the references.
    expect(() => convert(dir)).not.toThrow(/reference/)
    writeFileSync(db, csv.replace(/^1,Magenes et al\. \(2008\),/m, '1,Nobody (2099),'))
    expect(() => convert(dir)).toThrow(/specimen 1: unknown reference "Nobody \(2099\)"/)
  })

  // The dataset grows with each ingested contribution: the test pins the floor.
  it('has specimens numbered from 1 without a gap, 76 fields and its references', () => {
    // Nref 34 and 35 have nothing but their number.
    expect(specimens.length).toBeGreaterThanOrEqual(236)
    expect(specimens.map((s) => s.id)).toEqual(specimens.map((_, i) => i + 1))
    expect(fields).toHaveLength(76)
    expect(references.length).toBeGreaterThanOrEqual(33)
    expect(references.find((r) => r.nref === 31)?.citation).toBeNull()
  })

  it('joins Fig_references by Nref and BibTeX by key', () => {
    // Nref 14: the data from Petry & Beyer (2014), the photos from their 2015 paper.
    const petry = references.find((r) => r.nref === 14)!
    expect(petry.figCitation).toMatch(/^Petry, S\. and Beyer, K\. \(2015\)/)
    expect(petry.bibtex).toBeNull() // petry_beyer_2014 is missing from the .bib (#18)
    expect(references.find((r) => r.nref === 30)?.bibtex).toMatch(
      /^@article\{inzunzaaraya_et_al_2026,/
    )
  })

  it('keys the EPFL bilinear columns apart from the Pavia ones', () => {
    const vi = fields.filter((f) => f.category === 'VI').map((f) => f.key)
    const vii = fields.filter((f) => f.category === 'VII').map((f) => f.key)
    expect(vii).toEqual(vi.map((k) => `${k} [VII]`))
  })
})

describe('display()', () => {
  it('rounds numbers to 3 decimals and leaves text as it is', () => {
    expect(
      ['135.601465754327', '0.2', '2014', '25-55%', 'solid', '', null].map((v) => display(v))
    ).toEqual(['135.601', '0.2', '2014', '25-55%', 'solid', '', ''])
  })

  it('rounds to the decimals of the field, half away from zero, not truncated', () => {
    expect(display('1.005', 2)).toBe('1.01') // toFixed(2) gives 1.00
    expect(display('0.125', 2)).toBe('0.13')
    expect(display('-0.125', 2)).toBe('-0.13')
    expect(display('0.1749', 2)).toBe('0.17')
    expect(display('107.46', 0)).toBe('107')
    expect(display('2', 2)).toBe('2.00')
    expect(['1.25', '1', '2.5', '9.5'].map((v) => display(v, 3))).toEqual([
      '1.250',
      '1.000',
      '2.500',
      '9.500'
    ])
    expect(display('25-55%', 2)).toBe('25-55%')
    expect(display('0.0000001', 3)).toBe('0.000')
  })
})
