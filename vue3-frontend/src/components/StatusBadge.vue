<script setup lang="ts">
import { computed } from 'vue'

import type { OrderStatus } from '@/api/types'
import { orderStatusLabel } from '@/i18n/labels'

const props = defineProps<{ status: OrderStatus }>()

const variant = computed(
  () =>
    ({
      pending: 'badge-warning',
      paid: 'badge-info',
      shipped: 'badge-primary',
      delivered: 'badge-success',
      cancelled: 'badge-danger',
    })[props.status],
)
</script>

<template>
  <span class="badge" :class="variant">{{ orderStatusLabel(status) }}</span>
</template>

<style scoped>
.badge {
  text-transform: capitalize;
}
</style>
