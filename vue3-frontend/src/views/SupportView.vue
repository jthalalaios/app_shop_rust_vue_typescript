<script setup lang="ts">
// Customer support: start a live conversation about one of your orders, and follow it.
// ?order=<id> pre-fills the form (from an order page); ?c=<id> opens a conversation.
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { ApiError } from '@/api/http'
import SupportThread from '@/components/chat/SupportThread.vue'
import { t } from '@/i18n'
import { conversationStatusLabel } from '@/i18n/labels'
import { useSupportStore } from '@/stores/support'
import { useToastStore } from '@/stores/toast'
import { formatDateTime, queryInt } from '@/utils/format'

const support = useSupportStore()
const toast = useToastStore()
const route = useRoute()
const router = useRouter()

const form = reactive({ order_id: queryInt(route.query.order) ? String(queryInt(route.query.order)) : '', message: '' })
const errors = ref<Record<string, string[]>>({})
const starting = ref(false)
const loading = ref(true)

const selected = computed(() => queryInt(route.query.c))

function select(id: number | undefined): void {
  void router.replace({ query: id ? { c: String(id) } : {} })
}

onMounted(async () => {
  try {
    await support.loadMine()
    // From an order page: an open conversation about it continues instead of a new form
    const orderId = queryInt(route.query.order)
    const existing = orderId
      ? support.mine.find((c) => c.order_id === orderId && c.status !== 'closed')
      : support.mine.find((c) => c.status !== 'closed')
    if (existing && !selected.value) select(existing.id)
  } catch (err) {
    toast.error(err)
  } finally {
    loading.value = false
  }
})

async function start(): Promise<void> {
  errors.value = {}
  const orderId = Number(form.order_id)
  if (!Number.isInteger(orderId) || orderId < 1) {
    errors.value = { order_id: [t('support.order_invalid')] }
    return
  }
  starting.value = true
  try {
    const before = support.mine.some((c) => c.order_id === orderId && c.status !== 'closed')
    const thread = await support.open(orderId, form.message.trim())
    toast.success(before ? t('support.continued') : t('support.started'))
    form.message = ''
    select(thread.id)
  } catch (err) {
    if (err instanceof ApiError && err.isValidation) {
      errors.value = err.errors
      const other = err.unshown(['order_id', 'message'])
      if (other) toast.push(other, 'error', 6000)
    } else toast.error(err)
  } finally {
    starting.value = false
  }
}

const first = (field: string) => errors.value[field]?.[0]
</script>

<template>
  <div class="container page">
    <div class="page-head">
      <div>
        <h1>{{ $t('support.title') }}</h1>
        <p class="muted">{{ $t('support.lead') }}</p>
      </div>
    </div>

    <div class="support-layout">
      <aside class="stack">
        <form class="card" novalidate @submit.prevent="start">
          <div class="card-body stack">
            <h2 class="card-title">{{ $t('support.new') }}</h2>
            <div class="field">
              <label for="support-order">{{ $t('support.order_id') }}</label>
              <input
                id="support-order"
                v-model="form.order_id"
                class="input"
                inputmode="numeric"
                pattern="[0-9]*"
                :placeholder="$t('support.order_placeholder')"
                required
                :aria-invalid="!!first('order_id')"
              />
              <p v-if="first('order_id')" class="field-error">{{ first('order_id') }}</p>
            </div>
            <div class="field">
              <label for="support-message">{{ $t('support.message') }}</label>
              <textarea id="support-message" v-model="form.message" class="textarea" maxlength="500" required :aria-invalid="!!first('message')" />
              <p v-if="first('message')" class="field-error">{{ first('message') }}</p>
            </div>
            <button class="btn btn-primary" type="submit" :disabled="starting || !form.order_id || !form.message.trim()">
              {{ starting ? $t('support.starting') : $t('support.start') }}
            </button>
          </div>
        </form>

        <section class="card">
          <div class="card-body">
            <h2 class="card-title">{{ $t('support.mine') }}</h2>
            <div v-if="loading" class="skeleton" style="height: 120px" />
            <p v-else-if="support.mine.length === 0" class="muted">{{ $t('support.none') }}</p>
            <ul v-else class="conversations">
              <li v-for="c in support.mine" :key="c.id">
                <button type="button" class="conv" :class="{ active: c.id === selected }" :aria-current="c.id === selected ? 'true' : undefined" @click="select(c.id)">
                  <span class="row between">
                    <strong>{{ $t('support.order_ref', { id: c.order_id }) }}</strong>
                    <span class="badge" :class="{ 'badge-warning': c.status === 'waiting', 'badge-success': c.status === 'active' }">
                      {{ conversationStatusLabel(c.status) }}
                    </span>
                  </span>
                  <span class="muted small ellipsis">{{ c.subject }}</span>
                  <span class="muted small">{{ formatDateTime(c.updated_at) }}</span>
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
.support-layout {
  display: grid;
  grid-template-columns: minmax(260px, 340px) minmax(0, 1fr);
  gap: 20px;
  align-items: start;
}

.conversations {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.conv {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 2px;
  text-align: left;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border);
  background: var(--surface);
  color: var(--text);
  font: inherit;
  cursor: pointer;
}

.conv:hover,
.conv.active {
  background: var(--surface-2);
  border-color: var(--primary);
}

.between {
  justify-content: space-between;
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

@media (max-width: 900px) {
  .support-layout {
    grid-template-columns: 1fr;
  }
}
</style>
