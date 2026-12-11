/** The contribution API (behind the ingress at /api): check a submission, then open a review request. */

const BASE = '/api'

export type PickedFile = { path: string; file: File }
export type Picked = { files: PickedFile[]; skipped: string[] }

export type Issue = {
  message: string
  file: string | null
  row: number | null
  column: string | null
  value: string | null
  severity: 'error' | 'warning'
}

export type Contributor = {
  name: string
  email: string
  institution: string
  orcid: string
  note: string
}

// 'server': the server died, timed out or answered a 5xx or a body that is not
// JSON. The page then gives the contact address.
// 'lost': the server does not know the job of a submission (it restarted, or
// the job expired). The contributor sends the files again.
export type Failure =
  | { kind: 'error'; status: number; message: string }
  | { kind: 'server' }
  | { kind: 'lost' }
  | { kind: 'unknown' }
// `upload`: the ticket of the files that the server keeps after a valid check.
// A submission sends it in place of the files (see submit()).
export type CheckResult = { kind: 'ok'; valid: boolean; issues: Issue[]; upload?: string } | Failure
export type SubmitResult =
  | { kind: 'ok'; id: string; url: string; issues: Issue[] }
  | { kind: 'issues'; issues: Issue[] }
  | Failure

// JPEG and PNG photos go to the server: it takes them when it has Git LFS, and
// skips them with a warning when it has not. Other image types are not sent.
const IMAGE = /\.(webp|gif|tiff?|heic)$/i

function split(all: PickedFile[]): Picked {
  return {
    files: all.filter((f) => !IMAGE.test(f.path)),
    skipped: all.filter((f) => IMAGE.test(f.path)).map((f) => f.path)
  }
}

/** Files from an <input type="file">, with their path inside the chosen folder when there is one. */
export function filesFromInput(list: ArrayLike<File>): Picked {
  return split(Array.from(list, (file) => ({ path: file.webkitRelativePath || file.name, file })))
}

const fileOf = (e: FileSystemFileEntry) => new Promise<File>((ok, ko) => e.file(ok, ko))
const readBatch = (r: FileSystemDirectoryReader) =>
  new Promise<FileSystemEntry[]>((ok, ko) => r.readEntries(ok, ko))

async function walk(entry: FileSystemEntry): Promise<PickedFile[]> {
  if (entry.isFile) {
    return [
      { path: entry.fullPath.replace(/^\//, ''), file: await fileOf(entry as FileSystemFileEntry) }
    ]
  }
  const reader = (entry as FileSystemDirectoryEntry).createReader()
  const children: FileSystemEntry[] = []
  // readEntries returns at most 100 entries per call: read until it returns none.
  for (let batch = await readBatch(reader); batch.length; batch = await readBatch(reader)) {
    children.push(...batch)
  }
  return (await Promise.all(children.map(walk))).flat()
}

/** Files from a drop, folders walked recursively. */
export async function filesFromDrop(dt: DataTransfer): Promise<Picked> {
  // Entries must be taken before the first await: the DataTransfer empties after the event.
  const entries = Array.from(dt.items, (i) => i.webkitGetAsEntry()).filter(
    (e): e is FileSystemEntry => e != null
  )
  if (!entries.length) return filesFromInput(dt.files)
  return split((await Promise.all(entries.map(walk))).flat())
}

/** Issues by file (null = general), errors first: in each group, and groups with errors before the others. */
export function groupIssues(issues: Issue[]): { file: string | null; issues: Issue[] }[] {
  const groups = new Map<string | null, Issue[]>()
  for (const i of issues) groups.set(i.file, [...(groups.get(i.file) ?? []), i])
  const errorsFirst = (i: Issue[]) => (i.some((x) => x.severity === 'error') ? 0 : 1)
  return [...groups]
    .map(([file, list]) => ({
      file,
      issues: list.toSorted(
        (a, b) => Number(a.severity !== 'error') - Number(b.severity !== 'error')
      )
    }))
    .toSorted((a, b) => errorsFirst(a.issues) - errorsFirst(b.issues))
}

function form(files: PickedFile[], fields: Record<string, string> = {}) {
  const f = new FormData()
  for (const p of files) f.append('files', p.file, p.path)
  for (const [k, v] of Object.entries(fields)) if (v.trim()) f.append(k, v.trim())
  return f
}

type Body = {
  valid?: boolean
  issues?: Issue[]
  id?: string
  url?: string
  upload?: unknown
  detail?: unknown
  job?: unknown
}

/** The upload limits of the server (its settings). */
export type Limits = { max_files: number; max_file_bytes: number; max_total_bytes: number }

/** The server's upload limits, or null when it does not answer. */
export async function limits(): Promise<Limits | null> {
  try {
    const r = await fetch(BASE + '/limits')
    if (!r.ok) return null
    const j = (await r.json()) as Partial<Limits>
    const ok = ['max_files', 'max_file_bytes', 'max_total_bytes'].every(
      (k) => typeof j[k as keyof Limits] === 'number'
    )
    return ok ? (j as Limits) : null
  } catch {
    return null
  }
}

/** The first limit the picked files go over, or null: refused before the upload. */
export function overLimit(
  files: PickedFile[],
  l: Limits
): { kind: 'files' | 'file' | 'total'; name?: string } | null {
  if (files.length > l.max_files) return { kind: 'files' }
  const big = files.find((f) => f.file.size > l.max_file_bytes)
  if (big) return { kind: 'file', name: big.path }
  const total = files.reduce((n, f) => n + f.file.size, 0)
  return total > l.max_total_bytes ? { kind: 'total' } : null
}

/** What a submission job does on the server: it waits for another one, or it runs. */
export type JobState = 'queued' | 'running'

/**
 * Bytes sent so far and in total, while the browser uploads the files. After the
 * upload of a submission that runs as a job, `state` tells what the server does.
 */
export type Progress = (sent: number, total: number, state?: JobState) => void

type Reply = { status: number; body: Body } | null

/** The JSON body of a finished request, or null when the server failed (see Failure). */
function reply(status: number, json: unknown): Reply {
  if (status >= 500 || typeof json !== 'object' || json === null) return null
  return { status, body: json as Body }
}

/** POST with upload progress: fetch() cannot report the bytes sent, XMLHttpRequest can. */
function postWithProgress(path: string, body: FormData, onProgress: Progress): Promise<Reply> {
  return new Promise((resolve) => {
    const xhr = new XMLHttpRequest()
    xhr.open('POST', BASE + path)
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable) onProgress(e.loaded, e.total)
    }
    xhr.onload = () => {
      try {
        resolve(reply(xhr.status, JSON.parse(xhr.responseText)))
      } catch {
        resolve(null) // a body that is not JSON
      }
    }
    xhr.onerror = () => resolve(null) // network error, connection reset
    xhr.ontimeout = () => resolve(null)
    xhr.send(body)
  })
}

/** The status and the JSON body, or null when the server failed (see Failure). */
async function post(path: string, body: FormData, onProgress?: Progress): Promise<Reply> {
  if (onProgress && typeof XMLHttpRequest !== 'undefined') {
    return postWithProgress(path, body, onProgress)
  }
  try {
    const r = await fetch(BASE + path, { method: 'POST', body })
    return reply(r.status, await r.json())
  } catch {
    return null // network error, or a body that is not JSON
  }
}

const SERVER: Failure = { kind: 'server' }

/** The server's reason, as text; '' when it gave none (the page then names the status). */
function detail(body: Body): string {
  const d = body.detail
  if (typeof d === 'string') return d
  // An invalid contributor: [{loc: [..., field], msg}]
  if (Array.isArray(d)) {
    return d
      .map(
        (e: { loc?: unknown[]; msg?: string }) => `${String(e.loc?.at(-1) ?? '')}: ${e.msg ?? ''}`
      )
      .join('; ')
  }
  return ''
}

const failure = (status: number, body: Body): Failure => ({
  kind: 'error',
  status,
  message: detail(body)
})

export async function validate(files: PickedFile[], onProgress?: Progress): Promise<CheckResult> {
  const r = await post('/validate', form(files), onProgress)
  if (!r) return SERVER
  const { status, body } = r
  if (status !== 200) return failure(status, body)
  const result: CheckResult = { kind: 'ok', valid: !!body.valid, issues: body.issues ?? [] }
  if (typeof body.upload === 'string') result.upload = body.upload
  return result
}

/** The result of a submission, from the answer of the server. */
function submitted(r: Reply): SubmitResult {
  if (!r) return SERVER
  const { status, body } = r
  if (status === 201) {
    return { kind: 'ok', id: String(body.id), url: String(body.url), issues: body.issues ?? [] }
  }
  if (status === 422 && Array.isArray(body.issues)) return { kind: 'issues', issues: body.issues }
  return failure(status, body)
}

const POLL_MS = 3000
const POLL_FAILURES = 10
const POLL_MAX_MS = 30 * 60 * 1000

/** Waits `ms`, or less when the signal aborts. */
const sleep = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((done) => {
    const stop = () => {
      clearTimeout(timer)
      signal?.removeEventListener('abort', stop)
      done()
    }
    const timer = setTimeout(stop, ms)
    signal?.addEventListener('abort', stop)
  })

type Job = { state?: unknown; status?: unknown; result?: unknown }

/** Asks for the job until it is done, then gives the result of its answer. */
async function poll(
  job: string,
  onState: (state: JobState) => void,
  signal?: AbortSignal
): Promise<SubmitResult> {
  const end = Date.now() + POLL_MAX_MS
  // A network error, a 429 or a 5xx: the job can still run, so the poll continues.
  for (let failures = 0; failures < POLL_FAILURES && Date.now() < end;) {
    await sleep(POLL_MS, signal)
    // The caller left: nobody reads this result.
    if (signal?.aborted) return SERVER
    let j: Job | null = null
    try {
      const r = await fetch(`${BASE}/contributions/jobs/${encodeURIComponent(job)}`, { signal })
      if (r.status === 404) return { kind: 'lost' }
      if (r.status === 200) j = (await r.json()) as Job | null
    } catch {
      // counted below
    }
    if (j?.state === 'done' && typeof j.status === 'number') {
      return submitted(reply(j.status, j.result))
    }
    if (j?.state === 'queued' || j?.state === 'running') {
      failures = 0
      onState(j.state)
    } else {
      failures++
    }
  }
  // The polls failed or the time ran out: the job can still finish.
  return { kind: 'unknown' }
}

/**
 * Sends a submission. The server answers with the result, or with a job (202)
 * that this function polls until it is done: the result is the same.
 * The signal stops the poll (the upload continues).
 * With the ticket of a check, the request holds the ticket and no file. When
 * the server no longer has the files (409), the files are sent as without a
 * ticket.
 */
export async function submit(
  files: PickedFile[],
  contributor: Contributor,
  onProgress?: Progress,
  signal?: AbortSignal,
  ticket?: string
): Promise<SubmitResult> {
  // The last upload progress, given again with each job state.
  let bytes = 0
  let r = ticket ? await post('/contributions', form([], { ...contributor, upload: ticket })) : null
  if (!ticket || r?.status === 409) {
    r = await post(
      '/contributions',
      form(files, contributor),
      onProgress &&
        ((sent, total) => {
          bytes = total
          onProgress(sent, total)
        })
    )
  }
  if (r?.status === 202 && typeof r.body.job === 'string') {
    return poll(r.body.job, (state) => onProgress?.(bytes, bytes, state), signal)
  }
  return submitted(r)
}
