<script setup lang="ts">
// Language and currency pickers. Both persist on this device and, when signed in, on the
// account (see main.ts). Only currencies the API offers right now are listed.
import { computed } from 'vue'

import { isLocale, LOCALE_LABELS, LOCALES, locale, setLocale } from '@/i18n'
import { useCurrencyStore } from '@/stores/currency'

const currency = useCurrencyStore()

const selectedLocale = computed({
  get: () => locale.value,
  set: (value: string) => {
    if (isLocale(value)) setLocale(value)
  },
})

const options = computed(() => currency.currencies.filter((c) => c.available))
const selectedCurrency = computed({
  get: () => currency.active.code,
  set: (code: string) => currency.select(code),
})
</script>

<template>
  <div class="prefs">
    <label class="sr-only" for="pref-locale">{{ $t('nav.language') }}</label>
    <select id="pref-locale" v-model="selectedLocale" class="pref" :title="$t('nav.language')">
      <option v-for="code in LOCALES" :key="code" :value="code" :lang="code">
        {{ LOCALE_LABELS[code].short }} · {{ LOCALE_LABELS[code].name }}
      </option>
    </select>

    <template v-if="options.length > 1">
      <label class="sr-only" for="pref-currency">{{ $t('nav.currency') }}</label>
      <select id="pref-currency" v-model="selectedCurrency" class="pref" :title="$t('nav.currency')">
        <option v-for="c in options" :key="c.code" :value="c.code">{{ c.symbol }} {{ c.code }}</option>
      </select>
    </template>
  </div>
</template>

<style scoped>
.prefs {
  display: flex;
  gap: 4px;
}

.pref {
  max-width: 7.5rem;
  height: 36px;
  padding: 0 8px;
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--surface);
  color: var(--text);
  font: inherit;
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
}
</style>
