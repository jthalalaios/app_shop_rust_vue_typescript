<script setup lang="ts" generic="M extends ChatLine">
// A scrolling list of chat lines. Sticks to the bottom while the reader is at the bottom (new
// messages scroll into view) and leaves the position alone while they read older ones.
import { nextTick, onMounted, ref, watch } from 'vue'

import { roleLabel } from '@/i18n/labels'
import { formatDateTime, formatTime } from '@/utils/format'

import type { ChatLine } from './types'

const props = defineProps<{ messages: M[]; emptyText: string; label: string }>()
defineSlots<{ actions?: (props: { message: M }) => unknown; before?: () => unknown }>()

const scroller = ref<HTMLElement | null>(null)
let stick = true

function onScroll(): void {
  const el = scroller.value
  if (el) stick = el.scrollHeight - el.scrollTop - el.clientHeight < 80
}

async function toBottom(force = false): Promise<void> {
  await nextTick()
  const el = scroller.value
  if (el && (stick || force)) el.scrollTop = el.scrollHeight
}

// A new last message (prepending older ones keeps the last id, so it does not scroll);
// one's own message always scrolls into view
watch(
  () => props.messages[props.messages.length - 1]?.id,
  () => void toBottom(props.messages[props.messages.length - 1]?.mine === true),
)

onMounted(() => void toBottom(true))
defineExpose({ toBottom })
</script>

<template>
  <div ref="scroller" class="messages" role="log" :aria-label="label" aria-live="polite" @scroll.passive="onScroll">
    <slot name="before" />
    <p v-if="messages.length === 0" class="muted empty">{{ emptyText }}</p>
    <article v-for="m in messages" :key="m.id" class="msg" :class="{ mine: m.mine, staff: m.role && m.role !== 'user' }">
      <header class="meta">
        <strong class="author">{{ m.author }}</strong>
        <span v-if="m.role && m.role !== 'user'" class="badge badge-primary role">{{ roleLabel(m.role) }}</span>
        <time class="muted" :datetime="m.created_at" :title="formatDateTime(m.created_at)">{{ formatTime(m.created_at) }}</time>
        <span class="actions"><slot name="actions" :message="m" /></span>
      </header>
      <p class="body">{{ m.body }}</p>
    </article>
  </div>
</template>

<style scoped>
.messages {
  flex: 1;
  overflow-y: auto;
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 10px;
  overscroll-behavior: contain;
}

.empty {
  margin: auto;
  text-align: center;
}

.msg {
  max-width: min(640px, 85%);
  align-self: flex-start;
  padding: 8px 12px 10px;
  border-radius: var(--radius);
  background: var(--surface-2);
}

.msg.mine {
  align-self: flex-end;
  background: var(--primary-soft);
}

.msg.staff {
  border-left: 3px solid var(--primary);
}

.meta {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 0.8rem;
}

.role {
  font-size: 0.65rem;
}

.actions {
  margin-left: auto;
}

.body {
  margin: 4px 0 0;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
</style>
