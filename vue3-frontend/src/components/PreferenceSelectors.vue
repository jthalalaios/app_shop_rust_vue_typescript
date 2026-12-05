<script setup lang="ts">
// Language and currency pickers. Both persist on this device and, when signed in, on the
// account (see main.ts). Only currencies the API offers right now are listed.
import { computed, useId } from 'vue'

import { isLocale, LOCALE_LABELS, LOCALES } from '@/i18n'
import { currencyName } from '@/i18n/labels'
import { useCurrencyStore } from '@/stores/currency'
import { usePreferencesStore } from '@/stores/preferences'

const currency = useCurrencyStore()
const preferences = usePreferencesStore()
// The header renders this twice (mobile and desktop): ids must differ per instance
const uid = useId()

const selectedLocale = computed({
  get: () => preferences.locale,
  set: (value: string) => {
    if (isLocale(value)) preferences.locale = value
  },
})

const options = computed(() => currency.currencies.filter((c) => c.available))
/** "US Dollar · 1 EUR = 1.0825 USD": the name and the live rate, on hover */
function optionTitle(c: (typeof options.value)[number]): string {
  const name = currencyName(c.code, c.name)
  return c.is_base ? name : `${name} · ${currency.rateText(c)}`
}

const selectedCurrency = computed({
  get: () => currency.active.code,
  set: (code: string) => currency.select(code),
})
</script>

<template>
  <div class="prefs">
    <label class="sr-only" :for="`${uid}-locale`">{{ $t('nav.language') }}</label>
    <select :id="`${uid}-locale`" v-model="selectedLocale" class="pref" :title="$t('nav.language')">
      <option v-for="code in LOCALES" :key="code" :value="code" :lang="code">
        {{ LOCALE_LABELS[code].short }} · {{ LOCALE_LABELS[code].name }}
      </option>
    </select>

    <template v-if="options.length > 1">
      <label class="sr-only" :for="`${uid}-currency`">{{ $t('nav.currency') }}</label>
      <select :id="`${uid}-currency`" v-model="selectedCurrency" class="pref" :title="optionTitle(currency.active)">
        <option v-for="c in options" :key="c.code" :value="c.code" :title="optionTitle(c)">{{ c.symbol }} {{ c.code }}</option>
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
  max-width: 10rem;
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
