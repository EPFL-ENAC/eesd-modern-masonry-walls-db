import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  filesFromInput,
  groupIssues,
  limits,
  overLimit,
  submit,
  validate,
  type Issue
} from '../src/api/contribute.ts'

const file = (name: string, relative = '') =>
  Object.defineProperty(new File(['x'], name), 'webkitRelativePath', { value: relative })

const issue = (file: string | null, severity: Issue['severity'], message = ''): Issue => ({
  message,
  file,
  row: null,
  column: null,
  value: null,
  severity
})

describe('filesFromInput', () => {
  it('keeps relative paths, sends JPEG and PNG photos, skips other images', () => {
    const picked = filesFromInput([
      file('fd_curve_X.csv', 'masonry_walls/02_fd_curve/fd_curve_X.csv'),
      file('README.txt'),
      file('fig_setup_X.JPG', 'masonry_walls/07_fig_setup/fig_setup_X.JPG'),
      file('fig_mat_X.png', 'masonry_walls/09_fig_materials/fig_mat_X.png'),
      file('fig_cracks_X.heic', 'masonry_walls/10_fig_cracks/fig_cracks_X.heic')
    ])
    expect(picked.files.map((f) => f.path)).toEqual([
      'masonry_walls/02_fd_curve/fd_curve_X.csv',
      'README.txt',
      'masonry_walls/07_fig_setup/fig_setup_X.JPG',
      'masonry_walls/09_fig_materials/fig_mat_X.png'
    ])
    expect(picked.skipped).toEqual(['masonry_walls/10_fig_cracks/fig_cracks_X.heic'])
  })
})

describe('groupIssues', () => {
  it('groups by file, errors first', () => {
    const groups = groupIssues([
      issue('a.csv', 'warning', 'w1'),
      issue(null, 'warning', 'g'),
      issue('b.csv', 'warning', 'w2'),
      issue('b.csv', 'error', 'e2')
    ])
    expect(groups.map((g) => g.file)).toEqual(['b.csv', 'a.csv', null])
    expect(groups[0]!.issues.map((i) => i.message)).toEqual(['e2', 'w2'])
  })
})

describe('submit', () => {
  afterEach(() => vi.unstubAllGlobals())
  const who = { name: 'A', email: 'a@example.org', institution: 'X', orcid: '', note: '' }
  const reply = (status: number, body: unknown) =>
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(body), { status }))
    )

  it('maps 201 to ok', async () => {
    reply(201, { valid: true, issues: [], id: 'c1', url: 'https://github.com/x/pull/1' })
    expect(await submit([], who)).toEqual({
      kind: 'ok',
      id: 'c1',
      url: 'https://github.com/x/pull/1',
      issues: []
    })
  })

  it('maps 422 with issues to issues', async () => {
    const issues = [issue('a.csv', 'error')]
    reply(422, { valid: false, issues })
    expect(await submit([], who)).toEqual({ kind: 'issues', issues })
  })

  it('maps a FastAPI 422 to an error naming the field', async () => {
    reply(422, { detail: [{ loc: ['body', 'email'], msg: 'not an email' }] })
    expect(await submit([], who)).toEqual({
      kind: 'error',
      status: 422,
      message: 'email: not an email'
    })
  })

  it('maps 429 to an error with the detail', async () => {
    reply(429, { detail: 'later' })
    expect(await submit([], who)).toEqual({ kind: 'error', status: 429, message: 'later' })
  })
})

describe('server failures', () => {
  afterEach(() => vi.unstubAllGlobals())
  const who = { name: 'A', email: 'a@example.org', institution: 'X', orcid: '', note: '' }
  const answer = (status: number, text: string) => vi.fn(async () => new Response(text, { status }))
  const cases = {
    'a network error': vi.fn(async () => Promise.reject(new TypeError('Failed to fetch'))),
    'a 502 with an HTML body': answer(502, '<html><body>Bad Gateway</body></html>'),
    'a 500 with a JSON detail': answer(500, JSON.stringify({ detail: 'boom' })),
    'a 503 with a JSON detail': answer(503, JSON.stringify({ detail: 'later' })),
    'a 200 with a body that is not JSON': answer(200, 'OK'),
    'a 201 with a body that is not JSON': answer(201, '')
  }

  it.each(Object.entries(cases))('maps %s to a server failure', async (_, fetch) => {
    vi.stubGlobal('fetch', fetch)
    expect(await validate([])).toEqual({ kind: 'server' })
    expect(await submit([], who)).toEqual({ kind: 'server' })
  })
})

describe('upload progress', () => {
  afterEach(() => vi.unstubAllGlobals())
  const who = { name: 'A', email: 'a@example.org', institution: 'X', orcid: '', note: '' }

  /** A fake XMLHttpRequest: reports two progress steps, then answers `status` and `text`. */
  const fakeXhr = (status: number, text: string, fail = false) =>
    class {
      upload: { onprogress: ((e: ProgressEvent) => void) | null } = { onprogress: null }
      status = 0
      responseText = ''
      onload: (() => void) | null = null
      onerror: (() => void) | null = null
      ontimeout: (() => void) | null = null
      open() {}
      send() {
        const step = (loaded: number) =>
          this.upload.onprogress?.({ lengthComputable: true, loaded, total: 100 } as ProgressEvent)
        step(40)
        step(100)
        if (fail) return this.onerror?.()
        this.status = status
        this.responseText = text
        this.onload?.()
      }
    }

  it('reports the bytes sent and reads the answer', async () => {
    vi.stubGlobal('XMLHttpRequest', fakeXhr(200, JSON.stringify({ valid: true, issues: [] })))
    const seen: number[] = []
    const r = await validate([], (sent) => seen.push(sent))
    expect(seen).toEqual([40, 100])
    expect(r).toEqual({ kind: 'ok', valid: true, issues: [] })
  })

  it('maps a network error, a 502 and a body that is not JSON to a server failure', async () => {
    for (const Xhr of [fakeXhr(0, '', true), fakeXhr(502, '<html></html>'), fakeXhr(201, '')]) {
      vi.stubGlobal('XMLHttpRequest', Xhr)
      expect(await submit([], who, () => {})).toEqual({ kind: 'server' })
    }
  })

  it('keeps the 4xx detail', async () => {
    vi.stubGlobal('XMLHttpRequest', fakeXhr(400, JSON.stringify({ detail: 'File too large' })))
    expect(await validate([], () => {})).toEqual({
      kind: 'error',
      status: 400,
      message: 'File too large'
    })
  })
})

describe('limits', () => {
  afterEach(() => vi.unstubAllGlobals())
  const picked = (sizes: number[]) =>
    sizes.map((n, i) => ({ path: `f${i}.csv`, file: new File([new Uint8Array(n)], `f${i}.csv`) }))
  const l = { max_files: 3, max_file_bytes: 10, max_total_bytes: 20 }

  it('reads the limits of the server, or null', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response(JSON.stringify(l)))
    )
    expect(await limits()).toEqual(l)
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => new Response('nope', { status: 404 }))
    )
    expect(await limits()).toBeNull()
  })

  it('names the first limit the files go over', () => {
    expect(overLimit(picked([1, 2]), l)).toBeNull()
    expect(overLimit(picked([1, 1, 1, 1]), l)).toEqual({ kind: 'files' })
    expect(overLimit(picked([11]), l)).toEqual({ kind: 'file', name: 'f0.csv' })
    expect(overLimit(picked([10, 10, 10]), l)).toEqual({ kind: 'total' })
  })
})
