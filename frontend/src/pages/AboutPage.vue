<template>
  <div class="page-container about">
    <div class="epfl-eyebrow">{{ t('about.eyebrow') }}</div>
    <h1 class="about-title">{{ t('about.title') }}</h1>
    <p class="about-lead">{{ t('about.text', { n: rows.length }) }}</p>
    <h2 class="section-label">{{ t('about.sources') }}</h2>
    <ul class="about-sources">
      <li v-for="s in meta.sources" :key="s">{{ s }}</li>
    </ul>
    <p class="about-muted">
      {{ t('footer.lastUpdate', { date: lastUpdate }) }} · {{ t('footer.maintained') }}
      {{ t('footer.lab') }}
    </p>
    <h2 class="section-label">{{ t('about.thanks') }}</h2>
    <p class="about-text">{{ t('about.thanks1') }}</p>
    <p class="about-text">{{ t('about.thanks2') }}</p>
    <p class="about-text">{{ t('about.thanks3') }}</p>
    <div>
      <router-link class="epfl-btn epfl-btn-secondary" to="/documentation">
        {{ t('about.docs') }}
      </router-link>
    </div>
  </div>
</template>

<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import { meta, rows } from '../api/dataset.ts'

const { t } = useI18n()
const lastUpdate = new Date(meta.lastUpdate).toLocaleDateString('en-GB', {
  day: 'numeric',
  month: 'long',
  year: 'numeric',
  timeZone: 'UTC'
})
</script>

<style scoped lang="scss">
.about {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  padding-top: 4rem;
  padding-bottom: var(--space-6);
}

.about-title {
  margin: 0;
}

.about-lead {
  max-width: 47.5rem;
  margin: 0 0 var(--space-3);
  font-size: var(--fs-lead);
  font-weight: var(--w-light);
  line-height: 1.5;
}

.about-text {
  max-width: 47.5rem;
  margin: 0;
  line-height: 1.5;
}

.about-sources {
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
  max-width: 47.5rem;
  margin: 0;
  padding-left: 1.25rem;
}

.about-muted {
  margin: 0;
  font-size: 0.8125rem;
  color: var(--fg-muted);
}
</style>
