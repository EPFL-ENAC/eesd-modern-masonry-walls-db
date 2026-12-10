import {
  DATABASE_CSV,
  REFERENCES_CSV,
  byId,
  databaseCsv,
  databaseTable,
  fetchFile
} from '../api/dataset.ts'
import { parseCsv } from './csv.ts'
import { BOM, toCsv } from './csv.ts'
import type { Row } from './derive.ts'

/** Hand a blob to the browser as a file download. */
export function saveBlob(blob: Blob, name: string) {
  const a = Object.assign(document.createElement('a'), {
    href: URL.createObjectURL(blob),
    download: name
  })
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 0)
}

/** A .zip of path → content; jszip loads only when someone downloads. */
export async function zip(entries: [path: string, data: Blob | string][]): Promise<Blob> {
  const { default: JSZip } = await import('jszip')
  const z = new JSZip()
  for (const [path, data] of entries) z.file(path, data)
  return z.generateAsync({ type: 'blob' })
}

export const pad = (n: number) => String(n).padStart(4, '0')

/** The specimen's database row alone, as its own CSV. */
export async function saveSpecimenRow(r: Row) {
  saveBlob(new Blob([await databaseCsv(new Set([r.id]))]), `specimen_${pad(r.id)}.csv`)
}

/** Every file of one specimen plus its database row, in the dataset's folders. */
export async function saveSpecimenZip(r: Row) {
  const entries: [string, Blob | string][] = await Promise.all(
    r.files.map(async (p): Promise<[string, Blob]> => [p, await fetchFile(p)])
  )
  entries.push([`specimen_${pad(r.id)}.csv`, await databaseCsv(new Set([r.id]))])
  saveBlob(await zip(entries), `specimen_${pad(r.id)}.zip`)
}

/**
 * Submission template (open question 2): the database's 4 header rows, no specimen.
 * The category row tells apart the columns Pavia [VI] and EPFL [VII] share (Vbil+, δu+…).
 */
export async function saveTemplateCsv() {
  const header = (await databaseTable()).slice(0, 4)
  saveBlob(new Blob([BOM + toCsv(header)]), 'ModernMasonryDatabase_EIA_template.csv')
}

const EXAMPLE = 227 // N_id of SW0.1: it has every response file

/**
 * The starter kit: the submission folder as it should be, keyed by specimen name
 * (the curator renames to N_id on merge): the template with one example row, the
 * example's curves in their folders, the References CSV with its header only
 * (one row per new reference, optional), and a README.
 */
export async function saveStarterKit(readme: string) {
  const all = await databaseTable()
  // N_id is the curator's: the example leaves it blank.
  const id = all[3]!.indexOf('N_id')
  const example = [...all.find((r) => r[id] === String(EXAMPLE))!]
  example[id] = ''
  const r = byId.get(EXAMPLE)!
  const curves = await Promise.all(
    r.files
      .filter((p) => /^0[2-6]_/.test(p))
      .map(async (p): Promise<[string, Blob]> => [
        p.replace(pad(EXAMPLE), r.specimen),
        await fetchFile(p)
      ])
  )
  const [refHeader] = parseCsv(await (await fetchFile(REFERENCES_CSV)).text())
  const root = 'masonry_walls/'
  saveBlob(
    await zip([
      [root + DATABASE_CSV, BOM + toCsv([...all.slice(0, 4), example])],
      [root + REFERENCES_CSV, BOM + toCsv([refHeader!])],
      ...curves.map(([p, b]): [string, Blob] => [root + p, b]),
      [root + 'README.txt', readme]
    ]),
    'masonry_walls_starter_kit.zip'
  )
}
