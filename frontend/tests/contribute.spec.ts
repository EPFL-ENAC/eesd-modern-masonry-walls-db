import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  filesFromInput,
  groupIssues,
  limits,
  overLimit,
  submit,
  validate,
  type Issue,
  type JobState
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

  it('maps a 422 with an error list to an error naming the field', async () => {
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

describe('submission job', () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] }))
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })
  const who = { name: 'A', email: 'a@example.org', institution: 'X', orcid: '', note: '' }
  const created = { valid: true, issues: [], id: 'c1', url: 'https://github.com/x/pull/1' }

  /** What the server answers to the POST. */
  const post = (status: number, body: unknown) =>
    vi.stubGlobal('XMLHttpRequest', fakeXhr(status, JSON.stringify(body)))
  /** The result of a submission that the server answers at once. */
  const direct = (status: number, body: unknown) => {
    post(status, body)
    return submit([], who, () => {})
  }

  type Answer = [status: number, body: unknown] | Error
  const job = (state: string): Answer => [200, { job: 'j1', state }]
  const done = (status: number, result: unknown): Answer => [
    200,
    { job: 'j1', state: 'done', status, result }
  ]
  /** The answers to the polls, in order; the last one repeats. */
  const polls = (...answers: Answer[]) => {
    const fetch = vi.fn<(url: string) => Promise<Response>>(async () => {
      const a = answers.length > 1 ? answers.shift()! : answers[0]!
      if (a instanceof Error) throw a
      return new Response(typeof a[1] === 'string' ? a[1] : JSON.stringify(a[1]), { status: a[0] })
    })
    vi.stubGlobal('fetch', fetch)
    return fetch
  }
  /** Starts a submission that the server answers with a job. */
  const start = (states: JobState[] = [], signal?: AbortSignal) => {
    post(202, { job: 'j1', state: 'queued' })
    return submit([], who, (_sent, _total, state) => state && states.push(state), signal)
  }
  const wait = (n: number) => vi.advanceTimersByTimeAsync(3000 * n)
  /** The result of a job after `n` polls. */
  const submitJob = async (n: number) => {
    const r = start()
    await wait(n)
    return r
  }

  it('polls a job every 3 s and gives the result of a direct 201', async () => {
    const expected = await direct(201, created)
    const fetch = polls(job('queued'), job('running'), done(201, created))
    const states: JobState[] = []
    const r = start(states)
    await vi.advanceTimersByTimeAsync(2999)
    expect(fetch).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(fetch.mock.calls[0]![0]).toBe('/api/contributions/jobs/j1')
    await wait(2)
    expect(await r).toEqual(expected)
    expect(expected.kind).toBe('ok')
    expect(states).toEqual(['queued', 'running'])
    expect(fetch).toHaveBeenCalledTimes(3)
  })

  it('gives the report of a direct 422', async () => {
    const report = { valid: false, issues: [issue('a.csv', 'error')] }
    const expected = await direct(422, report)
    polls(done(422, report))
    expect(await submitJob(1)).toEqual(expected)
    expect(expected).toEqual({ kind: 'issues', issues: report.issues })
  })

  it('gives the error of a direct 502, and of a direct 429', async () => {
    for (const status of [502, 429]) {
      const expected = await direct(status, { detail: 'later' })
      polls(done(status, { detail: 'later' }))
      expect(await submitJob(1)).toEqual(expected)
    }
    expect(await direct(502, { detail: 'later' })).toEqual({ kind: 'server' })
  })

  it('maps a 404 on the poll to a lost job', async () => {
    const fetch = polls(job('running'), [404, { detail: 'No such job' }])
    expect(await submitJob(2)).toEqual({ kind: 'lost' })
    expect(fetch).toHaveBeenCalledTimes(2)
    polls([404, '<html>Not Found</html>'])
    expect(await submitJob(1)).toEqual({ kind: 'lost' })
  })

  it('continues after failed polls', async () => {
    polls(new TypeError('Failed to fetch'), [503, '<html></html>'], done(201, created))
    expect(await submitJob(3)).toMatchObject({ kind: 'ok', id: 'c1' })
  })

  it('stops after 10 failed polls in a row', async () => {
    const failures: Answer[] = Array.from({ length: 9 }, () => [429, { detail: 'later' }])
    const fetch = polls(...failures, job('running'), new TypeError('Failed to fetch'))
    // 9 failures, then one answer: the count starts again.
    const r = start()
    await wait(19)
    expect(fetch).toHaveBeenCalledTimes(19)
    await wait(1)
    expect(await r).toEqual({ kind: 'unknown' })
    await wait(3)
    expect(fetch).toHaveBeenCalledTimes(20)
  })

  it('stops after 30 minutes', async () => {
    const fetch = polls(job('running'))
    expect(await submitJob(600)).toEqual({ kind: 'unknown' })
    expect(fetch).toHaveBeenCalledTimes(600)
  })

  it('stops when the caller aborts', async () => {
    const fetch = polls(job('running'))
    const leaving = new AbortController()
    const r = start([], leaving.signal)
    await wait(2)
    leaving.abort()
    await r
    await wait(3)
    expect(fetch).toHaveBeenCalledTimes(2)
  })

  it('does not poll after a direct 201', async () => {
    const fetch = polls(job('running'))
    expect(await direct(201, created)).toEqual({
      kind: 'ok',
      id: 'c1',
      url: 'https://github.com/x/pull/1',
      issues: []
    })
    expect(fetch).not.toHaveBeenCalled()
  })
})

describe('checked files kept on the server', () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] }))
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })
  const who = { name: 'A', email: 'a@example.org', institution: 'X', orcid: '', note: '' }
  const files = [{ path: 'kit/a.csv', file: file('a.csv') }]
  const created = { valid: true, issues: [], id: 'c1', url: 'https://github.com/x/pull/1' }
  const ok = { kind: 'ok', id: 'c1', url: 'https://github.com/x/pull/1', issues: [] }
  const gone = { detail: 'The checked files are no longer on the server. Send them again.' }
  const json = (status: number, body: unknown) => new Response(JSON.stringify(body), { status })

  /**
   * The server: `ticket` answers a POST without progress (the request of a
   * ticket), `upload` answers a POST with progress (the files), and each poll
   * finds the job done. Returns the bodies of the two kinds of POST.
   */
  const server = (ticket: [number, unknown], upload: [number, unknown] = [500, {}]) => {
    const seen = { ticket: [] as FormData[], upload: [] as FormData[], polls: 0 }
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: string, init?: RequestInit) => {
        if (init?.method !== 'POST') {
          seen.polls++
          return json(200, { job: 'j1', state: 'done', status: 201, result: created })
        }
        seen.ticket.push(init.body as FormData)
        return json(...ticket)
      })
    )
    vi.stubGlobal(
      'XMLHttpRequest',
      class extends fakeXhr(upload[0], JSON.stringify(upload[1])) {
        send(body?: FormData) {
          seen.upload.push(body!)
          super.send()
        }
      }
    )
    return seen
  }
  /** A submission, with the progress it reports: [sent, total, state]. */
  const run = async (ticket?: string) => {
    const progress: unknown[][] = []
    const r = submit(files, who, (...step) => progress.push(step), undefined, ticket)
    await vi.advanceTimersByTimeAsync(3000)
    return { result: await r, progress }
  }
  const queued = { job: 'j1', state: 'queued' }

  it('gives the ticket of a valid check, and none without one', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => json(200, { valid: true, issues: [], upload: 't1' }))
    )
    expect(await validate(files)).toEqual({ kind: 'ok', valid: true, issues: [], upload: 't1' })
    const issues = [issue('a.csv', 'error')]
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => json(200, { valid: false, issues }))
    )
    expect(await validate(files)).toStrictEqual({ kind: 'ok', valid: false, issues })
  })

  it('submits the ticket with no file and gives the result of an upload', async () => {
    const seen = server([202, queued])
    const { result, progress } = await run('t1')
    expect(result).toEqual(ok)
    expect(seen.upload).toEqual([])
    expect(seen.ticket).toHaveLength(1)
    const body = seen.ticket[0]!
    expect(body.getAll('files')).toEqual([])
    expect(Object.fromEntries(body)).toEqual({
      name: 'A',
      email: 'a@example.org',
      institution: 'X',
      upload: 't1'
    })
    // No upload phase: nothing is reported before the job is done.
    expect(progress).toEqual([])
    expect(seen.polls).toBe(1)

    // The same result as the files in the request.
    const direct = server([500, {}], [202, queued])
    expect((await run()).result).toEqual(result)
    expect(direct.ticket).toEqual([])
  })

  it('reports the job states of a ticket without an upload phase', async () => {
    server([202, queued])
    vi.stubGlobal(
      'fetch',
      vi.fn(async (_url: string, init?: RequestInit) =>
        json(init?.method === 'POST' ? 202 : 200, { job: 'j1', state: 'running' })
      )
    )
    const progress: unknown[][] = []
    const leaving = new AbortController()
    const r = submit(files, who, (...step) => progress.push(step), leaving.signal, 't1')
    await vi.advanceTimersByTimeAsync(3000)
    expect(progress).toEqual([[0, 0, 'running']])
    leaving.abort()
    await r
  })

  it('sends the files when the server no longer has them (409)', async () => {
    const seen = server([409, gone], [202, queued])
    const { result, progress } = await run('t1')
    expect(result).toEqual(ok)
    expect(seen.ticket).toHaveLength(1)
    expect(seen.upload).toHaveLength(1)
    const body = seen.upload[0]!
    expect(body.has('upload')).toBe(false)
    expect((body.getAll('files') as File[]).map((f) => f.name)).toEqual(['kit/a.csv'])
    expect(body.get('email')).toBe('a@example.org')
    expect(progress).toEqual([
      [40, 100],
      [100, 100]
    ])
  })

  it('does not send the files after another answer to the ticket', async () => {
    const seen = server([429, { detail: 'later' }], [202, queued])
    expect((await run('t1')).result).toEqual({ kind: 'error', status: 429, message: 'later' })
    expect(seen.upload).toEqual([])
  })

  it('sends the files and no ticket without a ticket', async () => {
    const seen = server([500, {}], [202, queued])
    const { result, progress } = await run()
    expect(result).toEqual(ok)
    expect(seen.ticket).toEqual([])
    expect(seen.upload[0]!.has('upload')).toBe(false)
    expect(seen.upload[0]!.getAll('files')).toHaveLength(1)
    expect(progress).toEqual([
      [40, 100],
      [100, 100]
    ])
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
