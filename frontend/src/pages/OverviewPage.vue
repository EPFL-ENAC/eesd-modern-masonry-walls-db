<template>
  <div>
    <section class="page-container intro">
      <div class="intro-text">
        <div class="epfl-eyebrow">{{ t('overview.eyebrow') }}</div>
        <h1 class="intro-title">{{ t('overview.title') }}</h1>
        <p class="intro-lead">
          {{ t('overview.lead', { specimens: rows.length, references: references.length }) }}
        </p>
        <div class="intro-ctas">
          <router-link class="epfl-btn epfl-btn-primary" :to="database">
            {{ t('overview.explore') }}
          </router-link>
          <router-link class="epfl-btn epfl-btn-secondary" to="/documentation">
            {{ t('overview.glossary') }}
          </router-link>
          <!-- The flows sit below the fold on a laptop: say they are there. -->
          <a href="#flow-h" class="intro-more">{{ t('overview.toFlows') }}</a>
        </div>
      </div>
      <div class="intro-keys">
        <EpflKeyNumber
          v-for="k in keyNumbers"
          :key="k.label"
          :value="k.value"
          :label="t(k.label)"
        />
      </div>
    </section>

    <section class="page-container band" aria-labelledby="contains-h">
      <div class="band-head">
        <h2 id="contains-h" class="band-title">{{ t('overview.contains') }}</h2>
        <p class="band-hint" role="status">
          <template v-if="chips.length">
            {{ t('overview.selectedHint', { n: shown.length, total: rows.length }) }}
            <span v-for="c in chips" :key="c.label" class="chip">
              {{ c.label }}
              <button
                type="button"
                :aria-label="t('table.removeFilter', { filter: c.label })"
                @click="update(c.patch)"
              >
                <q-icon :name="matClose" />
              </button>
            </span>
            <button type="button" class="band-clear" @click="reset()">
              {{ t('overview.clear') }}
            </button>
            <router-link class="band-clear" :to="database">
              {{ t('overview.showDatabase') }}
            </router-link>
            <a href="#flow-h" class="band-clear">{{ t('overview.seeFlows') }}</a>
          </template>
          <template v-else>{{ t('overview.selectHint', { n: rows.length }) }}</template>
        </p>
      </div>
      <div class="donuts">
        <DonutFigure
          v-for="d in donuts"
          :key="d.key"
          :title="t(`overview.donuts.${d.key}`)"
          :tip="glossary(d.key)"
          :items="d.items"
          :selected="selected[d.key]"
          @select="toggle(d.key, $event)"
        />
      </div>
    </section>

    <section class="page-container band" aria-labelledby="flow-h">
      <div class="band-head">
        <h2 id="flow-h" class="band-title">{{ t('overview.connect') }}</h2>
        <div class="flow-legend">
          <span class="band-hint">{{ t('overview.colourBy') }}</span>
          <span v-for="[u] in units" :key="u" class="flow-chip">
            <span
              class="flow-swatch"
              :style="{ background: `var(${categoryToken('unit_type', u)})` }"
            />
            {{ u }}
          </span>
        </div>
      </div>
      <p class="flow-help">{{ t('overview.flowHelp') }}</p>
      <div class="flow-scroll">
        <div class="flow">
          <div class="flow-axes" aria-hidden="true">
            <span
              v-for="(a, i) in FLOW_AXES"
              :key="a"
              :data-tip="glossary(a)"
              :style="{ left: `${5 + (i * 90) / (FLOW_AXES.length - 1)}%` }"
            >
              {{ t(`overview.axes.${a}`) }}
            </span>
          </div>
          <VChart
            class="flow-chart"
            :option="flowOption"
            autoresize
            role="img"
            :aria-label="t('overview.flowSummary', { n: shown.length })"
            @click="onFlowClick"
          />
        </div>
      </div>
    </section>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import { useI18n } from 'vue-i18n'
import { format } from 'echarts/core'
import type { ECElementEvent, EChartsOption } from 'echarts'
import { matClose } from '@quasar/extras/material-icons'
import { fields, references, rows } from '../api/dataset.ts'
import { VChart, darkTooltip } from '../charts/echarts.ts'
import { FLOW_AXES, flows, nodeLabel, type Link } from '../charts/sankey.ts'
import { EpflKeyNumber } from 'epfl-design-system/kits/vue'
import DonutFigure from '../components/DonutFigure.vue'
import { useFilters } from '../composables/useFilters.ts'
import { useGlossary } from '../composables/useGlossary.ts'
import { CATEGORY_FILTER } from '../lib/filters.ts'
import { NA, counts, type Category } from '../lib/derive.ts'
import { categoryToken, cssColor, cssVar } from '../lib/tokens.ts'

const { t } = useI18n()
const glossary = useGlossary()

const keyNumbers = [
  { value: rows.length, label: 'overview.keySpecimens' },
  { value: references.length, label: 'overview.keyReferences' },
  { value: fields.length, label: 'overview.keyFields' }
]

const label = (key: Category, v: string) =>
  v === NA
    ? t('overview.notReported')
    : key === 'unit_type' || key === 'fm_group'
      ? t(`categories.${v}`)
      : v

// In the order of the flows' axes below, so a donut sits above its axis's neighbours.
const DONUT_KEYS = ['unit_type', 'fm_group', 'bin_H', 'bin_H0_H', 'bin_sigma0', 'bin_ALR'] as const
const donuts = DONUT_KEYS.map((key) => ({
  key,
  items: counts(rows, key).map(([value, count]) => ({
    value,
    count,
    label: label(key, value),
    color: categoryToken(key, value)
  }))
}))
const units = counts(rows, 'unit_type')

// The selection is the Database's filters, in the URL query: "Show in the database"
// opens the table on the same specimens (EESD, 19.11.2026).
const route = useRoute()
const { filters, filtered: shown, update, chips, reset } = useFilters()
const database = computed(() => ({ path: '/database', query: route.query }))
/** The selected value of each chart category. A click picks one value per category. */
const selected = computed(
  () =>
    Object.fromEntries(
      Object.entries(CATEGORY_FILTER).map(([c, k]) => [c, filters.value[k][0]])
    ) as Partial<Record<Category, string>>
)
const toggle = (key: Category, v: string) =>
  update({ [CATEGORY_FILTER[key]]: selected.value[key] === v ? [] : [v] })
// A block of the flows selects its category, like a donut segment (#26).
function onFlowClick(e: ECElementEvent) {
  if (e.dataType !== 'node') return
  const i = e.name.indexOf(':')
  toggle(e.name.slice(0, i) as Category, e.name.slice(i + 1))
}

function tooltip(params: unknown) {
  const p = params as { dataType?: string; name: string; value: number; data: Link }
  const enc = format.encodeHTML
  const share = (n: number) => Math.round((n / rows.length) * 100)
  if (p.dataType !== 'edge') {
    return `<b>${enc(nodeLabel(p.name))}</b><br>${t('overview.flowNode', { n: p.value, pct: share(p.value) })}`
  }
  const { source, target, unit, value } = p.data
  const pct = share(value)
  const count = t('overview.flowCount', { n: value, pct })
  const body = source.startsWith('unit_type:') ? count : `${enc(unit)} · ${count}`
  return `<b>${enc(nodeLabel(source))} → ${enc(nodeLabel(target))}</b><br>${body}`
}

const flowOption = computed<EChartsOption>(() => {
  // Every specimen stays in the chart: the selection is drawn strong, the rest faint.
  const { nodes } = flows(rows)
  const strong = flows(shown.value).links
  const rest = new Set(shown.value)
  const faint = chips.value.length ? flows(rows.filter((r) => !rest.has(r))).links : []
  const fg = cssColor('--fg')
  const primary = cssColor('--primary')
  const white = cssColor('--epfl-white')
  const n = rows.length
  const picked = (name: string) =>
    Object.entries(selected.value).some(([k, v]) => v && `${k}:${v}` === name)
  // As on masonrydb.epfl.ch: one quiet colour for every band, and the selection in
  // the colour of its unit type.
  const quiet = cssColor('--border-strong')
  const some = chips.value.length > 0
  return {
    textStyle: { fontFamily: cssVar('--font-sans') },
    tooltip: { ...darkTooltip(), formatter: tooltip },
    series: [
      {
        type: 'sankey',
        left: '5%',
        right: '5%',
        top: 8,
        bottom: 8,
        nodeWidth: 10,
        nodeGap: 8,
        layoutIterations: 0, // keep ORDERS order on every axis
        draggable: true,
        // Hovering a block or a band keeps what it connects to and fades the rest (#26).
        emphasis: { focus: 'adjacency' },
        data: nodes.map((node) => ({
          ...node,
          ...(picked(node.name) && { itemStyle: { color: primary } }),
          label: node.depth === FLOW_AXES.length - 1 ? { position: 'left' as const } : {}
        })),
        links: [
          ...strong.map((l) => ({
            ...l,
            lineStyle: some
              ? { color: cssColor(categoryToken('unit_type', l.unit)), opacity: 0.6 }
              : { color: quiet, opacity: 0.3 }
          })),
          ...faint.map((l) => ({ ...l, lineStyle: { color: quiet, opacity: 0.12 } }))
        ],
        itemStyle: { color: fg, borderWidth: 0 },
        lineStyle: { opacity: 0.42, curveness: 0.5 },
        label: {
          color: fg,
          fontSize: 12,
          fontWeight: 'bold',
          textBorderColor: white,
          textBorderWidth: 3,
          // build_charts.py's "label if taller than 9 px", as a share of specimens.
          formatter: (p) => ((p.value as number) / n > 0.025 ? nodeLabel(p.name) : '')
        }
      }
    ]
  }
})
</script>

<style scoped lang="scss">
.intro {
  display: grid;
  grid-template-columns: minmax(0, 7fr) minmax(0, 5fr);
  gap: var(--space-5);
  align-items: end;
  padding-top: var(--space-4);
  padding-bottom: var(--space-4);
}

.intro-text {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.intro-title {
  margin: 0;
}

.intro-lead {
  max-width: 42.5rem;
  margin: 0;
  font-size: var(--fs-lead);
  font-weight: var(--w-light);
  line-height: 1.5;
}

.intro-ctas {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-3);
  align-items: center;
  margin-top: var(--space-2);
}

.intro-more {
  color: var(--fg);
}

.intro-keys {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: var(--gutter);
}

.band {
  padding-top: var(--space-4);
  padding-bottom: var(--space-4);
  border-top: var(--border-w) solid var(--border-subtle);
}

.band-head {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-4);
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: var(--space-4);
}

.band-title {
  margin: 0;
  scroll-margin-top: var(--space-3);
  font-size: var(--fs-h3);
  font-weight: var(--w-bold);
  line-height: 1.35;
}

.band-hint {
  margin: 0;
  font-size: var(--fs-sm);
  color: var(--fg-muted);

  .chip {
    margin-left: var(--space-2);
    color: var(--fg);
  }
}

.band-clear {
  margin-left: var(--space-2);
  padding: 0;
  font: inherit;
  color: var(--fg);
  text-decoration: underline;
  cursor: pointer;
  background: none;
  border: 0;
}

.donuts {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: var(--space-4);
}

.flow-legend {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
  align-items: center;
}

.flow-chip {
  display: inline-flex;
  gap: 0.375rem;
  align-items: center;
  padding: var(--space-1) 0.625rem;
  font-size: 0.8125rem;
  border: var(--border-w) solid var(--epfl-gray-300);
  border-radius: var(--radius);
}

.flow-swatch {
  width: 0.5rem;
  height: 0.5rem;
}

.flow-help {
  max-width: 47.5rem;
  margin: calc(-1 * var(--space-4)) 0 var(--space-4);
  color: var(--fg-muted);
}

.flow-scroll {
  overflow-x: auto;
}

.flow {
  min-width: 60rem;
}

.flow-axes {
  position: relative;
  height: 2.5rem;
  font-size: var(--fs-sm);
  font-weight: var(--w-bold);

  span {
    position: absolute;
    white-space: nowrap;
    transform: translateX(-50%);
  }
}

.flow-chart {
  height: 28rem;
}

@media (width <= 64rem) {
  .intro {
    grid-template-columns: minmax(0, 1fr);
  }

  .donuts {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
