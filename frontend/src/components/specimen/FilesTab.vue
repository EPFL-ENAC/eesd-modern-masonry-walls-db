<template>
  <div class="files">
    <section>
      <div class="files-head">
        <h3 class="section-label">{{ t('specimen.files.raw') }}</h3>
        <button
          type="button"
          class="epfl-btn epfl-btn-primary epfl-btn-sm"
          :disabled="busy"
          @click="all"
        >
          {{ t('specimen.files.all') }}
        </button>
      </div>
      <ul class="files-list">
        <li v-for="p in row.files" :key="p" class="files-row">
          <span>{{ name(p) }}</span>
          <span class="files-desc">{{ t(`specimen.files.desc.${p.split('/')[0]}`) }}</span>
          <a
            :href="fileUrl(p)"
            :download="name(p)"
            :aria-label="t('specimen.files.download', { name: name(p) })"
          >
            <q-icon :name="matFileDownload" size="1.25rem" />
          </a>
        </li>
        <li class="files-row">
          <span>specimen_{{ pad(row.id) }}.csv</span>
          <span class="files-desc">{{ t('specimen.files.desc.row', { n: fields.length }) }}</span>
          <button
            type="button"
            class="files-icon"
            :aria-label="t('specimen.files.download', { name: `specimen_${pad(row.id)}.csv` })"
            @click="run(() => saveSpecimenRow(row))"
          >
            <q-icon :name="matFileDownload" size="1.25rem" />
          </button>
        </li>
      </ul>
      <p v-if="error" class="files-error" role="alert">{{ error }}</p>
    </section>

    <section class="cite">
      <h3 class="section-label">{{ t('specimen.files.citation') }}</h3>
      <!-- A reference with no citation text in the References CSV (#16): EESD fills the cell when the paper is out. -->
      <p class="cite-text">
        {{ reference?.citation ?? t('specimen.files.noCitation') }}
        <a v-if="reference?.linkDocument" :href="reference.linkDocument">{{
          doi(reference.linkDocument)
        }}</a>
      </p>
      <p v-if="reference?.linkData" class="cite-text">
        <a :href="reference.linkData">{{ t('specimen.files.data') }}</a>
      </p>
      <pre class="cite-bib">{{ reference?.bibtex ?? t('specimen.files.noBib') }}</pre>
      <div v-if="reference?.bibtex" class="cite-actions">
        <button type="button" class="epfl-btn epfl-btn-secondary epfl-btn-sm" @click="copyBib">
          {{ copied ? t('specimen.files.bibCopied') : t('specimen.files.copyBib') }}
        </button>
        <button type="button" class="epfl-btn epfl-btn-secondary epfl-btn-sm" @click="saveBib">
          {{ t('specimen.files.downloadBib') }}
        </button>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import { matFileDownload } from '@quasar/extras/material-icons'
import { fields, fileUrl, referenceById } from '../../api/dataset.ts'
import type { Row } from '../../lib/derive.ts'
import { pad, saveBlob, saveSpecimenRow, saveSpecimenZip } from '../../lib/download.ts'

const props = defineProps<{ row: Row }>()
const { t } = useI18n()

const reference = computed(() => referenceById.get(props.row.reference))
const name = (p: string) => p.split('/').pop()!
const doi = (url: string) => url.replace(/^https?:\/\/(dx\.)?doi\.org\//, 'doi:')
const saveBib = () => {
  const r = reference.value!
  saveBlob(new Blob([r.bibtex!]), `${r.bibKey}.bib`)
}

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
const copied = ref(false)
let copiedTimer: ReturnType<typeof setTimeout> | undefined
// No clipboard on plain http or when the permission is denied: run() shows the error.
const copyBib = () =>
  run(async () => {
    await navigator.clipboard.writeText(reference.value!.bibtex!)
    copied.value = true
    clearTimeout(copiedTimer)
    copiedTimer = setTimeout(() => (copied.value = false), 2000)
  })

const all = () => run(() => saveSpecimenZip(props.row))
</script>

<style scoped lang="scss">
.files {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--space-5);
}

.files-head {
  display: flex;
  gap: var(--space-3);
  align-items: center;
  justify-content: space-between;
  margin-bottom: 0.75rem;

  .section-label {
    margin: 0;
  }
}

.files-list {
  margin: 0;
  padding: 0;
  list-style: none;
  border-top: var(--border-w) solid var(--fg);
}

.files-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto auto;
  gap: var(--space-3);
  align-items: center;
  padding: 0.625rem var(--space-1);
  font-size: var(--fs-sm);
  border-bottom: var(--border-w) solid var(--border-subtle);

  a {
    line-height: 0;
    color: var(--fg);
  }
}

.files-desc {
  color: var(--fg-muted);
}

.files-icon {
  padding: 0;
  line-height: 0;
  color: var(--fg);
  cursor: pointer;
  background: none;
  border: 0;
}

.files-error {
  font-size: 0.75rem;
  color: var(--danger);
}

.cite {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);

  .section-label {
    margin: 0;
  }
}

.cite-text {
  margin: 0;
  font-size: 0.9375rem;
  line-height: 1.5;
}

.cite-bib {
  margin: 0;
  padding: var(--space-3);
  font-size: 0.75rem;
  line-height: 1.55;
  white-space: pre-wrap;
  background: var(--bg-subtle);
  border: var(--border-w) solid var(--border-subtle);
  border-radius: var(--radius);
}

.cite-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
}

@media (width <= 64rem) {
  .files {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
