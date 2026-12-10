<template>
  <div class="box columns">
    <h3 class="box-title">{{ t('columns.title') }}</h3>
    <details v-for="c in categories" :key="c.cat" class="cols-cat">
      <summary class="box-option">
        <input
          type="checkbox"
          :checked="c.shown === c.fields.length"
          :indeterminate="c.shown > 0 && c.shown < c.fields.length"
          :aria-label="
            t('columns.category', { name: label(c.cat), shown: c.shown, total: c.fields.length })
          "
          @change="toggle(c.fields, c.shown < c.fields.length)"
        />
        <span class="box-grow">{{ label(c.cat) }}</span>
        <span class="box-count">{{ c.shown }}/{{ c.fields.length }}</span>
        <q-icon :name="matExpandMore" class="cols-chev" />
      </summary>
      <div class="cols-fields">
        <label v-for="f in c.fields" :key="f.n" class="box-option">
          <input
            type="checkbox"
            :checked="model.includes(f.key)"
            :disabled="LOCKED.includes(f.key)"
            @change="toggle([f], !model.includes(f.key))"
          />
          <FieldLabel :field="f" />
        </label>
      </div>
    </details>
    <button
      type="button"
      class="epfl-btn epfl-btn-secondary epfl-btn-sm"
      @click="model = fields.map((f) => f.key)"
    >
      {{ t('columns.showAll', { n: fields.length }) }}
    </button>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import { matExpandMore } from '@quasar/extras/material-icons'
import { fields } from '../api/dataset.ts'
import type { Field } from '../api/types.ts'
import FieldLabel from './FieldLabel.vue'

const model = defineModel<string[]>({ required: true })
const { t } = useI18n()

const label = (cat: string) => `${cat} · ${t(`fieldCategories.${cat}`)}`
const categories = computed(() =>
  [...new Set(fields.map((f) => f.category))].map((cat) => {
    const of = fields.filter((f) => f.category === cat)
    return { cat, fields: of, shown: of.filter((f) => model.value.includes(f.key)).length }
  })
)

// The table's sticky pair: always shown.
const LOCKED = ['N_id', 'Specimen name']

function toggle(of: Field[], show: boolean) {
  const names = of.map((f) => f.key).filter((n) => !LOCKED.includes(n))
  model.value = show
    ? [...new Set([...model.value, ...names])]
    : model.value.filter((n) => !names.includes(n))
}
</script>

<style scoped lang="scss">
// Inside the Columns dropdown, which draws the frame.
.columns {
  width: 19rem;
  border: 0;
}

.cols-cat {
  summary {
    list-style: none;
    cursor: pointer;

    &::-webkit-details-marker {
      display: none;
    }
  }

  &[open] .cols-chev {
    transform: rotate(180deg);
  }
}

.cols-fields {
  display: flex;
  flex-direction: column;
  gap: 0.375rem;
  padding: var(--space-2) 0 var(--space-1) var(--space-4);
  font-size: 0.8125rem;
}
</style>
