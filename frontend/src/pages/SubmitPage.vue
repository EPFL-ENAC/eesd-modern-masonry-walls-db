<template>
  <div>
    <header class="submit-band">
      <div class="page-container submit-band-inner">
        <div class="submit-eyebrow">
          <router-link to="/" class="submit-eyebrow-link">{{ t('submit.contribute') }}</router-link>
          · {{ t('submit.database') }}
        </div>
        <h1 class="submit-title">{{ t('submit.title') }}</h1>
        <p class="submit-lead">{{ t('submit.lead') }}</p>
      </div>
    </header>

    <div class="page-container submit">
      <div class="submit-main">
        <div class="submit-tools">
          <h2 class="submit-label">{{ t('submit.specimens') }}</h2>
          <div class="submit-tool-row">
            <button
              type="button"
              class="epfl-btn epfl-btn-secondary epfl-btn-sm"
              :disabled="busy"
              @click="run(kit)"
            >
              <q-icon :name="matInventory2" />{{ t('submit.starterKit') }}
            </button>
            <button
              type="button"
              class="submit-tool"
              :disabled="busy"
              @click="run(saveTemplateCsv)"
            >
              <q-icon :name="matFileDownload" />{{ t('submit.template') }}
            </button>
            <router-link class="submit-tool" :to="{ path: '/documentation', hash: '#glossary' }">
              <q-icon :name="matDescription" />{{ t('submit.dictionary') }}
            </router-link>
            <a class="submit-tool" href="#guide"
              ><q-icon :name="matMenuBook" />{{ t('submit.guide') }}</a
            >
          </div>
        </div>
        <p v-if="error" class="submit-error" role="alert">{{ error }}</p>

        <div class="submit-text">
          <p>{{ t('submit.p1', { n: fields.length }) }}</p>
          <i18n-t keypath="submit.p2" tag="p" scope="global">
            <template #file><code>fd_curve_SW0.1.csv</code></template>
          </i18n-t>
          <p>
            {{ t('submit.p3') }} <a href="#guide">{{ t('submit.guide') }}</a>
          </p>
        </div>

        <div
          class="drop"
          :class="{ 'drop-over': over }"
          @dragover.prevent="over = true"
          @dragleave="over = false"
          @drop.prevent="onDrop"
        >
          <q-icon :name="matUpload" size="1.5rem" />
          <p class="drop-title">{{ t('submit.dropTitle') }}</p>
          <p class="drop-text">{{ t('submit.dropText') }}</p>
          <p v-if="limitsInfo" class="drop-text">
            {{
              t('submit.limits', {
                files: limitsInfo.max_files,
                file: size(limitsInfo.max_file_bytes),
                total: size(limitsInfo.max_total_bytes)
              })
            }}
          </p>
          <div class="drop-actions">
            <button
              type="button"
              class="epfl-btn epfl-btn-secondary epfl-btn-sm"
              @click="folderInput?.click()"
            >
              <q-icon :name="matFolderOpen" />{{ t('submit.chooseFolder') }}
            </button>
            <button
              type="button"
              class="epfl-btn epfl-btn-secondary epfl-btn-sm"
              @click="filesInput?.click()"
            >
              <q-icon :name="matUpload" />{{ t('submit.chooseFiles') }}
            </button>
          </div>
          <input ref="folderInput" type="file" webkitdirectory hidden @change="onInput" />
          <input
            ref="filesInput"
            type="file"
            multiple
            accept=".csv,.zip,.gz,.tgz,.txt"
            hidden
            @change="onInput"
          />
        </div>

        <section v-if="picked.files.length || picked.skipped.length" class="picked">
          <div class="picked-head">
            <h2 class="submit-label">{{ t('submit.files', { n: picked.files.length }) }}</h2>
            <button type="button" class="submit-tool" @click="clear">
              <q-icon :name="matClose" />{{ t('submit.clear') }}
            </button>
          </div>
          <ul class="picked-list">
            <li v-for="f in picked.files" :key="f.path">
              <code>{{ f.path }}</code>
            </li>
          </ul>
          <p v-if="picked.skipped.length" class="picked-skipped">
            {{ t('submit.skipped', { n: picked.skipped.length }) }}
            <code v-for="p in picked.skipped" :key="p">{{ p }}</code>
          </p>
        </section>

        <section v-if="check" class="issues" aria-live="polite">
          <p class="epfl-alert" :class="check.valid ? 'epfl-alert-success' : 'epfl-alert-danger'">
            {{
              check.valid
                ? t('submit.valid', { n: check.files.length })
                : t('submit.invalid', { n: errorCount })
            }}
            <template v-if="warningCount">{{ t('submit.warnings', { n: warningCount }) }}</template>
          </p>
          <div v-for="g in groups" :key="g.file ?? ''" class="issue-group">
            <h3 class="issue-file">
              <code v-if="g.file">{{ g.file }}</code><template v-else>{{
                t('submit.general')
              }}</template>
            </h3>
            <ul class="issue-list">
              <li v-for="(i, n) in g.issues" :key="n" class="issue" :class="i.severity">
                <span class="issue-severity">{{ t(`submit.severity.${i.severity}`) }}</span>
                <span v-if="i.row != null || i.column" class="issue-where">{{
                  [
                    i.row != null ? t('submit.row', { n: i.row }) : '',
                    i.column ? t('submit.column', { c: i.column }) : ''
                  ]
                    .filter(Boolean)
                    .join(' · ')
                }}</span>
                {{ i.message }}
                <code v-if="i.value != null">{{ i.value }}</code>
              </li>
            </ul>
          </div>
        </section>

        <!-- handoff-Q2: only the manual row editor is still closed; it has no design yet. -->
        <button type="button" class="add-manual" disabled>
          <q-icon :name="matAdd" />{{ t('submit.addManual') }}
        </button>

        <form class="submit-bar" @submit.prevent="send">
          <h2 class="submit-label">{{ t('submit.contributor') }}</h2>
          <p class="submit-note">{{ t('submit.public') }}</p>
          <div class="contributor">
            <label v-for="k in FIELDS" :key="k" :class="{ wide: k === 'note' }">
              <span class="epfl-label"
                >{{ t(`submit.fields.${k}`) }}
                <template v-if="!OPTIONAL.includes(k)">*</template></span
              >
              <textarea v-if="k === 'note'" v-model="who.note" class="epfl-input" rows="3" />
              <input
                v-else
                v-model="who[k]"
                class="epfl-input"
                :type="k === 'email' ? 'email' : 'text'"
                :required="!OPTIONAL.includes(k)"
                :autocomplete="AUTOCOMPLETE[k]"
              />
            </label>
          </div>
          <div class="submit-actions">
            <button
              type="button"
              class="epfl-btn epfl-btn-secondary epfl-btn-sm"
              :disabled="!picked.files.length || checking || sending"
              @click="runCheck"
            >
              {{ checking ? t('submit.checking') : t('submit.check') }}
            </button>
            <button
              type="submit"
              class="epfl-btn epfl-btn-primary epfl-btn-sm"
              :disabled="!canSubmit"
            >
              <q-spinner v-if="sending" size="1em" />
              <q-icon v-else :name="matSend" />{{
                sending ? t('submit.sending') : t('submit.submit')
              }}
            </button>
          </div>
          <p v-if="failure" class="epfl-alert epfl-alert-danger" role="alert">{{ failure }}</p>
          <div v-if="checking || sending" class="submit-progress" role="status" aria-live="polite">
            <template v-if="uploading">
              <q-linear-progress :value="sent / total" color="primary" />
              <p>{{ t('submit.uploading', { p: percent, sent: mb(sent), total: mb(total) }) }}</p>
            </template>
            <template v-else>
              <q-linear-progress indeterminate color="primary" />
              <p v-if="sending">
                {{
                  t(jobState === 'queued' ? 'submit.queuedDetail' : 'submit.sendingDetail', {
                    n: picked.files.length,
                    s: elapsed
                  })
                }}
              </p>
              <p v-else>
                {{ t('submit.checkingDetail', { n: picked.files.length, s: elapsed }) }}
              </p>
            </template>
          </div>
          <p v-if="receipt" class="epfl-alert epfl-alert-success" role="status">
            {{ t('submit.receipt', { id: receipt.id }) }}
            <a :href="receipt.url" target="_blank" rel="noopener">{{ t('submit.reviewLink') }}</a>
          </p>
          <p class="submit-note">{{ t('submit.note', { repo: DATA_REPO_NAME }) }}</p>
        </form>
      </div>

      <aside id="guide" class="guide" :aria-label="t('submit.guideTitle')">
        <div class="guide-head">
          <div class="guide-title-row">
            <h2 class="submit-label">{{ t('submit.guideTitle') }}</h2>
            <a :href="REPO" class="guide-github"
              >{{ t('submit.github') }} <q-icon :name="matOpenInNew"
            /></a>
          </div>
          <div role="tablist" class="guide-tabs" :aria-label="t('submit.guideTitle')">
            <button
              v-for="id in ['guide', 'dictionary'] as const"
              :id="`guide-tab-${id}`"
              :key="id"
              type="button"
              role="tab"
              class="guide-tab"
              :aria-selected="tab === id"
              aria-controls="guide-panel"
              @click="tab = id"
            >
              {{ t(`submit.tabs.${id}`) }}
              <span v-if="id === 'dictionary'" class="guide-count">{{ fields.length }}</span>
            </button>
          </div>
        </div>

        <div
          id="guide-panel"
          role="tabpanel"
          :aria-labelledby="`guide-tab-${tab}`"
          class="guide-body"
        >
          <template v-if="tab === 'guide'">
            <h3 class="guide-h3">{{ t('submit.layout') }}</h3>
            <p class="guide-muted">{{ t('submit.layoutIntro') }}</p>
            <div class="tree">
              <code>masonry_walls/</code>
              <div v-for="e in TREE" :key="e.path" class="tree-entry">
                <code>{{ e.path }}</code>
                <div class="tree-desc">
                  <span class="pill" :class="{ required: e.required }">
                    {{ t(e.required ? 'submit.required' : 'submit.optional') }}
                  </span>
                  {{ t(`submit.tree.${e.key}`, { n: fields.length }) }}
                  <code v-if="e.columns">{{ e.columns }}</code>
                </div>
              </div>
            </div>
            <button type="button" class="guide-kit" :disabled="busy" @click="run(kit)">
              <q-icon :name="matInventory2" />{{ t('submit.downloadKit') }}
            </button>
            <p class="guide-empty">
              {{ t('submit.noGuide') }} <a :href="REPO">{{ t('submit.github') }}</a>
            </p>
          </template>
          <ul v-else class="dict">
            <template v-for="(f, i) in fields" :key="f.n">
              <!-- Pavia [VI] and EPFL [VII] share their field names: the category tells them apart. -->
              <li v-if="f.category !== fields[i - 1]?.category" class="dict-cat">
                {{ f.category }} · {{ f.categoryName }}
              </li>
              <li class="dict-row">
                <span class="dict-name"><FieldLabel :field="f" units /></span>
                <span v-if="REQUIRED.has(f.key)" class="pill required">{{
                  t('submit.required')
                }}</span>
                <span v-else-if="CURATOR.includes(f.key)" class="guide-muted">{{
                  t('submit.curator')
                }}</span>
                <span class="dict-def">{{ f.definition }}</span>
              </li>
            </template>
          </ul>
        </div>
      </aside>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import {
  matAdd,
  matClose,
  matDescription,
  matFileDownload,
  matFolderOpen,
  matInventory2,
  matMenuBook,
  matOpenInNew,
  matSend,
  matUpload
} from '@quasar/extras/material-icons'
import { fields, rows } from '../api/dataset.ts'
import FieldLabel from '../components/FieldLabel.vue'
import { saveStarterKit, saveTemplateCsv } from '../lib/download.ts'
import {
  filesFromDrop,
  filesFromInput,
  groupIssues,
  limits,
  overLimit,
  submit,
  validate,
  type Contributor,
  type Limits,
  type Failure,
  type Issue,
  type JobState,
  type Picked,
  type PickedFile
} from '../api/contribute.ts'

const { t } = useI18n()

// Open question 2: submissions become review requests on this repository.
const REPO_NAME = 'EPFL-ENAC/eesd-modern-masonry-walls-db'
const REPO = `https://github.com/${REPO_NAME}`
// A submission becomes a review request on the data repository.
const DATA_REPO_NAME = 'EPFL-ENAC/eesd-modern-masonry-walls-data'
const CONTACT = 'enacit4research@epfl.ch'
// Required: the columns every specimen in the database fills (open question 2); N_id is the curator's.
// Reference may stay empty: the curator completes it.
const CURATOR = ['N_id']
const REQUIRED = new Set(
  fields
    .filter(
      (f) =>
        !CURATOR.includes(f.key) &&
        f.key !== 'Reference' &&
        rows.every((r) => r.values[f.key] != null)
    )
    .map((f) => f.key)
)
const CURVE = 'drift [%], horizontal_force [kN]'
// The submission folder mirrors the dataset, keyed by specimen name.
const TREE = [
  { key: 'table', path: 'ModernMasonryDatabase_EIA_Database.csv', required: true },
  { key: 'references', path: '01_references/ModernMasonryDatabase_EIA_References.csv' },
  { key: 'fd', path: '02_fd_curve/fd_curve_<specimen>.csv', columns: CURVE },
  {
    key: 'envelope',
    path: '03_envelope_Pavia/ · 04_envelope_EPFL/envelope_<specimen>_pos.csv · _neg.csv (· _pos_cycle<M>.csv…)',
    columns: CURVE
  },
  {
    key: 'bilinear',
    path: '05_bilinear_curve_Pavia/ · 06_bilinear_curve_EPFL/bilinear_<specimen>_pos.csv · _neg.csv (· _pos_cycle<M>.csv…)',
    columns: CURVE
  },
  { key: 'photos', path: '07_fig_setup/ … 10_fig_cracks/fig_<kind>_<specimen>.jpg' }
].map((e) => ({ required: false, columns: '', ...e }))

const tab = ref<'guide' | 'dictionary'>('guide')

const busy = ref(false)
const error = ref('')
async function run(job: () => Promise<void>) {
  busy.value = true
  error.value = ''
  try {
    await job()
  } catch (e) {
    error.value = t('export.failed', { reason: (e as Error).message })
  } finally {
    busy.value = false
  }
}
// Placeholders as parameters: vue-i18n flags "<…>" in a message as HTML.
const kit = () =>
  saveStarterKit(t('submit.readme', { n: fields.length, s: '<specimen>', k: '<kind>' }))

const FIELDS = ['name', 'email', 'institution', 'orcid', 'note'] as const
const OPTIONAL: string[] = ['orcid', 'note']
const AUTOCOMPLETE: Record<string, string> = {
  name: 'name',
  email: 'email',
  institution: 'organization',
  orcid: 'off'
}

const folderInput = ref<HTMLInputElement>()
const filesInput = ref<HTMLInputElement>()
const over = ref(false)
const picked = ref<Picked>({ files: [], skipped: [] })
// The last check, with the files it ran on: Submit needs it valid for the current files.
// `upload` is the ticket of the files that the server keeps: Submit sends it in
// place of the files. A new selection forgets the check and its ticket (see use()).
const check = ref<{
  files: PickedFile[]
  valid: boolean
  issues: Issue[]
  upload?: string
} | null>(null)
const checking = ref(false)
const sending = ref(false)
// A failed check or submission, shown beside the buttons.
const failure = ref('')
// Seconds since Check or Submit, and the bytes the browser has sent: a large upload
// takes a while, and both show that it moves.
const elapsed = ref(0)
const sent = ref(0)
const total = ref(0)
const uploading = computed(() => total.value > 0 && sent.value < total.value)
const percent = computed(() => Math.floor((100 * sent.value) / Math.max(total.value, 1)))
const mb = (bytes: number) => (bytes / 1e6).toFixed(0)
// What the server does with a submission that runs as a job.
const jobState = ref<JobState | null>(null)
const onProgress = (s: number, t: number, state?: JobState) => {
  sent.value = s
  total.value = t
  jobState.value = state ?? null
}
// Leaving the page stops the poll of a submission job.
const leaving = new AbortController()
onBeforeUnmount(() => leaving.abort())

/** Resets the progress and counts the seconds; the returned function stops the count. */
function track(): () => void {
  elapsed.value = 0
  sent.value = 0
  total.value = 0
  jobState.value = null
  const timer = setInterval(() => elapsed.value++, 1000)
  return () => clearInterval(timer)
}
const receipt = ref<{ id: string; url: string } | null>(null)
const who = reactive<Contributor>({ name: '', email: '', institution: '', orcid: '', note: '' })

const groups = computed(() => groupIssues(check.value?.issues ?? []))
const errorCount = computed(
  () => check.value?.issues.filter((i) => i.severity === 'error').length ?? 0
)
const warningCount = computed(
  () => check.value?.issues.filter((i) => i.severity === 'warning').length ?? 0
)
const canSubmit = computed(
  () =>
    !sending.value &&
    !checking.value &&
    check.value?.valid === true &&
    check.value.files === picked.value.files &&
    [who.name, who.email, who.institution].every((v) => v.trim())
)

const failed = (f: Failure) =>
  f.kind === 'server'
    ? t('submit.serverError', { email: CONTACT })
    : f.kind === 'lost'
      ? t('submit.lostJob', { email: CONTACT })
      : f.kind === 'unknown'
        ? t('submit.unknownResult', { email: CONTACT })
        : f.message || t('submit.failed', { status: f.status })

// The server's upload limits, shown by the drop zone and checked before an upload.
const limitsInfo = ref<Limits | null>(null)
onMounted(async () => {
  limitsInfo.value = await limits()
})
const size = (bytes: number) =>
  bytes >= 2 ** 30 ? `${+(bytes / 2 ** 30).toFixed(1)} GiB` : `${Math.round(bytes / 2 ** 20)} MiB`

function use(p: Picked) {
  picked.value = p
  check.value = null
  receipt.value = null
  error.value = ''
  failure.value = ''
  const over = limitsInfo.value && overLimit(p.files, limitsInfo.value)
  if (over && limitsInfo.value) {
    const l = limitsInfo.value
    failure.value =
      over.kind === 'files'
        ? t('submit.tooManyFiles', { n: p.files.length, max: l.max_files })
        : over.kind === 'file'
          ? t('submit.fileTooLarge', { name: over.name, max: size(l.max_file_bytes) })
          : t('submit.tooLarge', { max: size(l.max_total_bytes) })
    return
  }
  if (p.files.length) void runCheck()
}

function onInput(e: Event) {
  const input = e.target as HTMLInputElement
  use(filesFromInput(input.files ?? []))
  input.value = '' // picking the same folder again fires change again
}

async function onDrop(e: DragEvent) {
  over.value = false
  if (e.dataTransfer) use(await filesFromDrop(e.dataTransfer))
}

function clear() {
  use({ files: [], skipped: [] })
}

async function runCheck() {
  const files = picked.value.files
  // The result for these files is on the page: no second upload.
  if (check.value?.files === files) return
  checking.value = true
  failure.value = ''
  const stop = track()
  try {
    const r = await validate(files, onProgress)
    if (files !== picked.value.files) return // the files changed while checking
    if (r.kind === 'ok') {
      check.value = { files, valid: r.valid, issues: r.issues, upload: r.upload }
    } else failure.value = failed(r)
  } finally {
    stop()
    checking.value = false
  }
}

async function send() {
  if (!canSubmit.value) return
  const files = picked.value.files
  // A ticket works once: the page forgets it before the request.
  const ticket = check.value?.upload
  if (check.value) check.value.upload = undefined
  sending.value = true
  failure.value = ''
  const stop = track()
  try {
    const r = await submit(files, who, onProgress, leaving.signal, ticket)
    if (r.kind === 'ok') receipt.value = { id: r.id, url: r.url }
    else if (r.kind === 'issues') check.value = { files, valid: false, issues: r.issues }
    else failure.value = failed(r)
  } finally {
    stop()
    sending.value = false
  }
}
</script>

<style scoped lang="scss">
.submit-progress {
  display: flex;
  flex-direction: column;
  gap: 0.5rem;
  margin-top: 0.75rem;

  p {
    margin: 0;
  }
}

.submit-band {
  border-bottom: var(--border-w) solid var(--fg);
}

.submit-band-inner {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  padding-top: var(--space-5);
  padding-bottom: var(--gutter);
}

.submit-eyebrow {
  font-size: 0.8125rem;
  color: var(--fg-muted);
  text-transform: uppercase;
  letter-spacing: 0.06em;
}

.submit-eyebrow-link {
  color: var(--primary);
  text-decoration: none;
}

.submit-title {
  margin: 0;
  font-weight: var(--w-light);
}

.submit-lead {
  max-width: 40rem;
  margin: 0;
  line-height: 1.5;
  color: var(--fg-muted);
}

.submit {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 25rem;
  gap: var(--space-5);
  align-items: start;
  padding-top: var(--gutter);
  padding-bottom: 4rem;
}

.submit-main {
  display: flex;
  flex-direction: column;
  gap: 1.75rem;
  min-width: 0;
}

.submit-tools {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-3);
  align-items: center;
  justify-content: space-between;
  padding-bottom: 0.75rem;
  border-bottom: var(--border-w) solid var(--border-subtle);
}

.submit-label {
  margin: 0;
  font-size: 1rem;
  font-weight: var(--w-bold);
  text-transform: uppercase;
  letter-spacing: 0.02em;
}

.submit-tool-row {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-4);
  align-items: center;
}

.submit-tool {
  display: inline-flex;
  gap: 0.375rem;
  align-items: center;
  padding: 0;
  font: inherit;
  font-size: var(--fs-sm);
  font-weight: var(--w-bold);
  color: var(--fg);
  text-decoration: none;
  cursor: pointer;
  background: none;
  border: 0;
}

.submit-error {
  margin: 0;
  font-size: 0.75rem;
  color: var(--danger);
}

.submit-text {
  max-width: 42rem;
  font-size: 0.9375rem;
  line-height: 1.6;

  p {
    margin: 0 0 0.75rem;
  }

  code {
    color: var(--fg);
  }
}

.drop {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  align-items: center;
  padding: var(--space-5) var(--space-4);
  color: var(--fg-muted);
  text-align: center;
  border: calc(1.5 * var(--border-w)) dashed var(--border-strong);
}

.drop-title {
  margin: 0;
  font-size: 1.125rem;
  font-weight: var(--w-bold);
  color: var(--fg);
}

.drop-text {
  max-width: 42rem;
  margin: 0;
  font-size: 0.8125rem;
  line-height: 1.5;
}

.drop-actions {
  display: flex;
  gap: var(--space-2);
  margin-top: var(--space-2);
}

.add-manual {
  display: inline-flex;
  gap: var(--space-2);
  align-items: center;
  justify-content: center;
  padding: 0.875rem;
  font: inherit;
  font-weight: var(--w-bold);
  color: var(--fg-muted);
  background: none;
  border: var(--border-w) dashed var(--border-strong);
  border-radius: var(--radius);
}

.submit-bar {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;
  padding: 1.25rem;
  border: var(--border-w) solid var(--border);
}

.contributor {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
  gap: var(--space-3);

  .wide {
    grid-column: 1 / -1;
  }
}

.drop-over {
  border-color: var(--primary);
}

.picked,
.issues {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  font-size: var(--fs-sm);
}

.picked-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
}

.picked-list {
  max-height: 12rem;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}

.picked-skipped {
  margin: 0;
  color: var(--fg-muted);

  code {
    margin-left: var(--space-2);
  }
}

.issues .epfl-alert {
  margin: 0;
}

.issue-file {
  margin: var(--space-2) 0 0;
  font-size: var(--fs-sm);
  font-weight: var(--w-bold);
}

.issue-list {
  margin: 0;
  padding: 0;
  list-style: none;
}

.issue {
  padding: var(--space-1) var(--space-2);
  border-left: calc(3 * var(--border-w)) solid var(--warning);

  &.error {
    border-left-color: var(--danger);
  }
}

.issue-severity {
  margin-right: var(--space-2);
  font-weight: var(--w-bold);
  color: var(--warning-fg);
  text-transform: uppercase;

  .error & {
    color: var(--danger-fg);
  }
}

.issue-where {
  margin-right: var(--space-2);
  color: var(--fg-muted);
}

.submit-actions {
  display: flex;
  gap: var(--space-2);
}

.submit-note {
  margin: 0;
  font-size: 0.8125rem;
  color: var(--fg-muted);
}

.guide {
  position: sticky;
  top: var(--gutter);
  border: var(--border-w) solid var(--border);
}

.guide-head {
  padding: 1.25rem 1.25rem 0;
  border-bottom: var(--border-w) solid var(--border-subtle);
}

.guide-title-row {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
}

.guide-github {
  font-size: 0.8125rem;
  color: var(--fg-muted);
  text-decoration: none;
}

.guide-tabs {
  display: flex;
  gap: 1.25rem;
  margin-top: 0.75rem;
}

.guide-tab {
  margin-bottom: calc(-1 * var(--border-w));
  padding: 0 0 var(--space-2);
  font: inherit;
  font-size: 0.9375rem;
  font-weight: var(--w-bold);
  color: var(--fg-muted);
  cursor: pointer;
  background: none;
  border: 0;
  border-bottom: 0.1875rem solid transparent;

  &[aria-selected='true'] {
    color: var(--fg);
    border-bottom-color: var(--primary);
  }
}

.guide-count {
  padding: 0 0.375rem;
  font-size: 0.75rem;
  font-weight: var(--w-normal);
  background: var(--bg-subtle);
  border-radius: var(--radius);
}

.guide-body {
  padding: 1.25rem;
  font-size: 0.8125rem;
}

.guide-h3 {
  margin: 0 0 var(--space-2);
  font-size: 0.9375rem;
  font-weight: var(--w-bold);
  text-transform: uppercase;
}

.guide-muted {
  margin: 0 0 var(--space-3);
  color: var(--fg-muted);
}

.tree {
  display: flex;
  flex-direction: column;
  gap: 0.75rem;

  code {
    font-size: 0.75rem;
    color: var(--fg);
    overflow-wrap: anywhere;
  }
}

.tree-entry {
  padding-left: var(--space-3);
}

.tree-desc {
  padding: var(--space-1) 0 0 0.75rem;
  color: var(--fg-muted);

  code {
    color: var(--fg-muted);
  }
}

.pill {
  display: inline-block;
  padding: 0 var(--space-2);
  font-size: 0.6875rem;
  font-weight: var(--w-bold);
  color: var(--fg-muted);
  text-transform: uppercase;
  border: var(--border-w) solid var(--border-strong);
  border-radius: var(--radius-pill);

  &.required {
    color: var(--danger-fg);
    border-color: var(--danger);
  }
}

.guide-kit {
  display: inline-flex;
  gap: 0.375rem;
  align-items: center;
  margin: 1.25rem 0 0;
  padding: 0;
  font: inherit;
  font-weight: var(--w-bold);
  color: var(--fg);
  text-decoration: underline;
  cursor: pointer;
  background: none;
  border: 0;
}

.guide-empty {
  margin: var(--space-3) 0 0;
  padding-top: var(--space-3);
  color: var(--fg-muted);
  border-top: var(--border-w) solid var(--border-subtle);
}

.dict {
  max-height: 60vh;
  margin: 0;
  padding: 0;
  overflow-y: auto;
  list-style: none;
}

.dict-cat {
  padding: var(--space-3) 0 var(--space-1);
  font-size: 0.8125rem;
  font-weight: var(--w-bold);
  color: var(--fg-muted);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.dict-row {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-1) var(--space-2);
  align-items: baseline;
  padding: var(--space-2) 0;
  border-bottom: var(--border-w) solid var(--border-subtle);
}

.dict-name {
  font-weight: var(--w-bold);
}

.dict-def {
  flex-basis: 100%;
  color: var(--fg-muted);
}

@media (width <= 64rem) {
  .submit {
    grid-template-columns: minmax(0, 1fr);
  }

  .guide {
    position: static;
  }
}
</style>
