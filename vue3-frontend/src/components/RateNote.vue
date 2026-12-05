<script setup lang="ts">
// The exchange rate behind converted prices: which rate, both ways, and from when. Shown
// wherever prices are converted, so a customer always knows what checkout will charge.
import { computed } from 'vue'

import { currencyName } from '@/i18n/labels'
import { useCurrencyStore } from '@/stores/currency'
import { formatDateTime } from '@/utils/format'

const currency = useCurrencyStore()

const updated = computed(() => {
  const at = currency.active.rate_updated_at
  return at ? formatDateTime(at) : ''
})
</script>

<template>
  <p v-if="currency.isConverted" class="rate-note muted small">
    {{
      $t('money.rate_note', {
        currency: currencyName(currency.active.code, currency.active.name),
        base: currency.base.code,
        rate: currency.rateText(),
        inverse: currency.inverseRateText(),
        time: updated,
      })
    }}
  </p>
</template>

<style scoped>
.rate-note {
  margin: 8px 0 0;
  font-size: 0.82rem;
  line-height: 1.45;
}
</style>
