<script setup lang="ts">
// One support conversation: live messages, and the actions the viewer may take on it
// (accept as staff, write, close). Used by the customer page and the staff desk.
import { computed, onBeforeUnmount, ref, watch } from 'vue'

import { ApiError } from '@/api/http'
import { Permission } from '@/auth/permissions'
import { t } from '@/i18n'
import { conversationStatusLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useRealtimeStore } from '@/stores/realtime'
import { useSupportStore } from '@/stores/support'
import { useToastStore } from '@/stores/toast'
import { formatDateTime } from '@/utils/format'

import Composer from './Composer.vue'
import MessageList from './MessageList.vue'
import type { ChatLine } from './types'

const MAX_CHARS = 2000

const props = defineProps<{ id: number }>()
const auth = useAuthStore()
const realtime = useRealtimeStore()
const support = useSupportStore()
const toast = useToastStore()

const error = ref('')
const busy = ref(false)
let release: (() => void) | null = null

watch(
  () => props.id,
  async (id) => {
    release?.()
    release = realtime.watchConversation(id)
    error.value = ''
    try {
      await support.loadThread(id)
    } catch (err) {
      error.value = err instanceof ApiError ? err.display : t('support.load_failed')
    }
  },
  { immediate: true },
)

onBeforeUnmount(() => release?.())

const thread = computed(() => support.threads[props.id] ?? null)
const me = computed(() => auth.user?.id)
const isCustomer = computed(() => thread.value?.customer_id === me.value)
const isOperator = computed(() => thread.value?.operator_id === me.value)
const isStaff = computed(() => auth.can(Permission.SupportManage))

const canAccept = computed(() => isStaff.value && !isCustomer.value && thread.value?.status === 'waiting')
const canWrite = computed(() => {
  const th = thread.value
  if (!th || th.status === 'closed') return false
  return isCustomer.value || (isOperator.value && th.status === 'active')
})
const canClose = computed(
  () => thread.value !== null && thread.value.status !== 'closed' && (isCustomer.value || isOperator.value || auth.user?.role === 'admin'),
)

const lines = computed<ChatLine[]>(() =>
  (thread.value?.messages ?? []).map((m) => ({
    id: m.id,
    body: m.body,
    created_at: m.created_at,
    author: m.sender_name ?? t('support.deleted_user'),
    role: m.sender_role,
    mine: m.sender_id === me.value,
  })),
)

async function accept(): Promise<void> {
  busy.value = true
  try {
    const accepted = await support.accept(props.id)
    toast.success(t('support.accepted', { name: accepted.customer_name }))
  } catch (err) {
    toast.error(err)
  } finally {
    busy.value = false
  }
}

async function close(): Promise<void> {
  if (!window.confirm(t('support.close_confirm'))) return
  busy.value = true
  try {
    await support.close(props.id)
    toast.success(t('support.closed_toast'))
  } catch (err) {
    toast.error(err)
  } finally {
    busy.value = false
  }
}

const send = (body: string) => support.send(props.id, body)
</script>

<template>
  <section class="card thread">
    <p v-if="error" class="alert" role="alert">{{ error }}</p>
    <div v-else-if="!thread" class="skeleton loading" />
    <template v-else>
      <header class="head">
        <div>
          <h2>
            <RouterLink v-if="isCustomer" :to="{ name: 'order', params: { id: thread.order_id } }">
              {{ $t('support.order_ref', { id: thread.order_id }) }}
            </RouterLink>
            <RouterLink v-else-if="auth.can(Permission.OrdersViewAll)" :to="{ name: 'order', params: { id: thread.order_id } }">
              {{ $t('support.order_ref', { id: thread.order_id }) }}
            </RouterLink>
            <template v-else>{{ $t('support.order_ref', { id: thread.order_id }) }}</template>
          </h2>
          <p class="muted small">
            <template v-if="!isCustomer">{{ $t('support.customer') }}: {{ thread.customer_name }} · </template>
            {{ formatDateTime(thread.created_at) }}
            <template v-if="thread.operator_name"> · {{ $t('support.accepted_by', { name: thread.operator_name }) }}</template>
          </p>
        </div>
        <div class="row">
          <span
            class="badge"
            :class="{ 'badge-warning': thread.status === 'waiting', 'badge-success': thread.status === 'active' }"
          >
            {{ conversationStatusLabel(thread.status) }}
          </span>
          <button v-if="canAccept" class="btn btn-primary btn-sm" type="button" :disabled="busy" @click="accept">
            {{ busy ? $t('support.accepting') : $t('support.accept') }}
          </button>
          <button v-if="canClose" class="btn btn-sm" type="button" :disabled="busy" @click="close">{{ $t('support.close') }}</button>
        </div>
      </header>

      <MessageList :messages="lines" :empty-text="thread.subject" :label="$t('support.title')" />

      <p v-if="thread.status === 'waiting' && isCustomer" class="note muted small">{{ $t('support.waiting_note') }}</p>
      <p v-else-if="thread.status === 'closed'" class="note muted small">{{ $t('support.closed_note') }}</p>

      <Composer
        v-if="canWrite"
        :send="send"
        :max-length="MAX_CHARS"
        :placeholder="$t('support.write')"
        :label="$t('chat.message_label')"
        :blocked-reason="realtime.isOpen ? null : $t('chat.connecting')"
      />
    </template>
  </section>
</template>

<style scoped>
.thread {
  display: flex;
  flex-direction: column;
  height: min(72vh, 760px);
  min-height: 420px;
  overflow: hidden;
}

.loading {
  flex: 1;
  margin: 16px;
}

.head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 14px 16px;
  border-bottom: 1px solid var(--border);
}

.head h2 {
  margin: 0;
  font-size: 1.1rem;
}

.small {
  margin: 2px 0 0;
  font-size: 0.82rem;
}

.note {
  padding: 0 16px;
}
</style>
