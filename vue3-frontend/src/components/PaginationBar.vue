<script setup lang="ts">
import { computed } from 'vue'

import type { PageMeta } from '@/api/types'
import { formatNumber } from '@/i18n'

const props = defineProps<{ meta: PageMeta }>()
const emit = defineEmits<{ change: [page: number] }>()

/** 1 … 4 5 [6] 7 8 … 42 */
const pages = computed<(number | '…')[]>(() => {
  const { current_page: current, last_page: last } = props.meta
  const set = new Set<number>([1, last, current, current - 1, current + 1, current - 2, current + 2])
  const sorted = [...set].filter((p) => p >= 1 && p <= last).sort((a, b) => a - b)
  const out: (number | '…')[] = []
  sorted.forEach((p, i) => {
    const prev = sorted[i - 1]
    if (prev !== undefined && p - prev > 1) out.push('…')
    out.push(p)
  })
  return out
})

function go(page: number): void {
  if (page >= 1 && page <= props.meta.last_page && page !== props.meta.current_page) emit('change', page)
}
</script>

<template>
  <nav v-if="meta.total > 0" class="pagination" :aria-label="$t('pagination.label')">
    <p class="muted summary">
      {{ $t('pagination.showing', { from: formatNumber(meta.from ?? 0), to: formatNumber(meta.to ?? 0), total: formatNumber(meta.total) }) }}
    </p>
    <div v-if="meta.last_page > 1" class="pages">
      <button class="btn btn-sm" type="button" :disabled="meta.current_page <= 1" :aria-label="$t('common.previous')" @click="go(meta.current_page - 1)">‹</button>
      <template v-for="(p, i) in pages" :key="`${p}-${i}`">
        <span v-if="p === '…'" class="gap" aria-hidden="true">…</span>
        <button
          v-else
          class="btn btn-sm"
          :class="{ 'btn-primary': p === meta.current_page }"
          type="button"
          :aria-current="p === meta.current_page ? 'page' : undefined"
          @click="go(p)"
        >
          {{ p }}
        </button>
      </template>
      <button class="btn btn-sm" type="button" :disabled="meta.current_page >= meta.last_page" :aria-label="$t('common.next')" @click="go(meta.current_page + 1)">›</button>
    </div>
  </nav>
</template>

<style scoped>
.pagination {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  margin-top: 24px;
}

.summary {
  margin: 0;
  font-size: 0.9rem;
}

.pages {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.pages .btn {
  min-width: 36px;
}

.gap {
  padding: 0 4px;
  color: var(--text-muted);
}
</style>
