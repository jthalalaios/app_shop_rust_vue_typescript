<script setup lang="ts">
// Staff support desk: the live queue of waiting customers (oldest first), the conversations this
// operator handles, and the selected conversation (?c=<id>). New requests arrive over the
// WebSocket as toasts and, if allowed, desktop notifications.
import { computed, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import type { Conversation } from '@/api/types'
import SupportThread from '@/components/chat/SupportThread.vue'
import { t } from '@/i18n'
import { conversationStatusLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useSupportStore } from '@/stores/support'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, formatTime, queryInt } from '@/utils/format'

const support = useSupportStore()
const auth = useAuthStore()
const toast = useToastStore()
const route = useRoute()
const router = useRouter()

const selected = computed(() => queryInt(route.query.c))
const active = computed(() => support.mine.filter((c) => c.status === 'active'))
const closed = computed(() => support.mine.filter((c) => c.status === 'closed').slice(0, 10))
const notificationsSupported = typeof Notification !== 'undefined'

function select(id: number): void {
  void router.replace({ query: { c: String(id) } })
}

onMounted(async () => {
  try {
    await Promise.all([support.loadQueue(), support.loadMine()])
  } catch (err) {
    toast.error(err)
  }
})

async function accept(conversation: Conversation): Promise<void> {
  try {
    await support.accept(conversation.id)
    toast.success(t('support.accepted', { name: conversation.customer_name }))
    select(conversation.id)
  } catch (err) {
    toast.error(err)
  }
}

async function enableNotifications(): Promise<void> {
  if (await support.enableNotifications()) toast.success(t('support.notifications_on'))
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>{{ $t('support.desk') }}</h1>
        <p class="muted">{{ $t('support.desk_lead') }}</p>
      </div>
      <button v-if="notificationsSupported && !support.notificationsAllowed" class="btn btn-sm" type="button" @click="enableNotifications">
        {{ $t('support.notifications_enable') }}
      </button>
    </div>

    <div class="desk">
      <aside class="stack">
        <section class="card">
          <div class="card-body">
            <h2 class="card-title">
              {{ $t('support.queue') }}
              <span v-if="support.waitingCount" class="badge badge-danger">{{ support.waitingCount }}</span>
            </h2>
            <p v-if="support.queue.length === 0" class="muted">{{ $t('support.queue_empty') }}</p>
            <ul v-else class="list">
              <li v-for="c in support.queue" :key="c.id" class="item" :class="{ current: c.id === selected }">
                <button type="button" class="open" @click="select(c.id)">
                  <strong>{{ c.customer_name }}</strong>
                  <span class="muted small">{{ $t('support.order_ref', { id: c.order_id }) }} · {{ $t('support.waiting_since', { time: formatTime(c.created_at) }) }}</span>
                  <span class="muted small ellipsis">{{ c.subject }}</span>
                </button>
                <button
                  v-if="c.customer_id !== auth.user?.id"
                  class="btn btn-primary btn-sm"
                  type="button"
                  @click="accept(c)"
                >
                  {{ $t('support.accept') }}
                </button>
              </li>
            </ul>
          </div>
        </section>

        <section class="card">
          <div class="card-body">
            <h2 class="card-title">{{ $t('support.my_active') }}</h2>
            <p v-if="active.length === 0" class="muted">{{ $t('support.none') }}</p>
            <ul v-else class="list">
              <li v-for="c in active" :key="c.id" class="item" :class="{ current: c.id === selected }">
                <button type="button" class="open" @click="select(c.id)">
                  <strong>{{ c.customer_name }}</strong>
                  <span class="muted small">{{ $t('support.order_ref', { id: c.order_id }) }} · {{ formatDateTime(c.updated_at) }}</span>
                </button>
              </li>
            </ul>
          </div>
        </section>

        <section v-if="closed.length" class="card">
          <div class="card-body">
            <h2 class="card-title">{{ $t('support.all_recent') }}</h2>
            <ul class="list">
              <li v-for="c in closed" :key="c.id" class="item" :class="{ current: c.id === selected }">
                <button type="button" class="open" @click="select(c.id)">
                  <strong>{{ c.customer_name }}</strong>
                  <span class="muted small">{{ $t('support.order_ref', { id: c.order_id }) }} · {{ conversationStatusLabel(c.status) }}</span>
                </button>
              </li>
            </ul>
          </div>
        </section>
      </aside>

      <SupportThread v-if="selected" :id="selected" :key="selected" />
      <section v-else class="card placeholder">
        <p class="muted">{{ $t('support.select') }}</p>
      </section>
    </div>
  </div>
</template>

<style scoped>
.desk {
  display: grid;
  grid-template-columns: minmax(260px, 340px) minmax(0, 1fr);
  gap: 20px;
  align-items: start;
}

.card-title {
  display: flex;
  align-items: center;
  gap: 8px;
}

.list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border);
}

.item.current {
  border-color: var(--primary);
  background: var(--surface-2);
}

.open {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  text-align: left;
  padding: 4px 6px;
  border: 0;
  background: none;
  color: var(--text);
  font: inherit;
  cursor: pointer;
}

.small {
  font-size: 0.82rem;
}

.ellipsis {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.placeholder {
  min-height: 420px;
  display: grid;
  place-items: center;
}

@media (max-width: 1100px) {
  .desk {
    grid-template-columns: 1fr;
  }
}
</style>
