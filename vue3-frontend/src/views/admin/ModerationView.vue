<script setup lang="ts">
// Who is muted in the community chat, by whom, until when; unmute from here. Muting happens
// from a message in the chat itself.
import { onMounted, ref } from 'vue'

import { chatApi } from '@/api'
import type { MuteListItem } from '@/api/types'
import EmptyState from '@/components/EmptyState.vue'
import { t } from '@/i18n'
import { roleLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'
import { formatDateTime } from '@/utils/format'

const auth = useAuthStore()
const toast = useToastStore()
const mutes = ref<MuteListItem[] | null>(null)
const busy = ref<number | null>(null)

async function load(): Promise<void> {
  try {
    mutes.value = await chatApi.mutes()
  } catch (err) {
    toast.error(err)
  }
}
onMounted(load)

/** Mirrors the API policy (which decides): operators unmute customers, admins non-admins */
function canUnmute(m: MuteListItem): boolean {
  if (m.user_id === auth.user?.id) return false
  return auth.user?.role === 'admin' ? m.user_role !== 'admin' : m.user_role === 'user'
}

async function unmute(m: MuteListItem): Promise<void> {
  busy.value = m.user_id
  try {
    await chatApi.unmute(m.user_id)
    toast.success(t('chat.unmuted_user', { name: m.user_name }))
    await load()
  } catch (err) {
    toast.error(err)
  } finally {
    busy.value = null
  }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>{{ $t('titles.moderation') }}</h1>
        <p class="muted">{{ $t('admin.moderation.lead') }}</p>
      </div>
      <RouterLink to="/chat" class="btn btn-sm">{{ $t('nav.chat') }}</RouterLink>
    </div>

    <div v-if="mutes === null" class="skeleton" style="height: 200px; border-radius: 14px" />
    <EmptyState v-else-if="mutes.length === 0" :title="$t('chat.no_mutes')" />
    <div v-else class="table-wrap">
      <table class="table">
        <thead>
          <tr>
            <th>{{ $t('admin.users.user') }}</th>
            <th>{{ $t('chat.muted_users') }}</th>
            <th>{{ $t('chat.reason') }}</th>
            <th class="num">{{ $t('common.actions') }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="m in mutes" :key="m.user_id">
            <td>
              <strong>{{ m.user_name }}</strong> <span class="badge">{{ roleLabel(m.user_role) }}</span>
              <div class="muted small">{{ m.user_email }}</div>
            </td>
            <td class="small">
              {{ m.expires_at ? $t('chat.until', { date: formatDateTime(m.expires_at) }) : $t('chat.permanent') }}
              <div v-if="m.muted_by_name" class="muted">{{ $t('chat.muted_by', { name: m.muted_by_name }) }} · {{ formatDateTime(m.created_at) }}</div>
            </td>
            <td class="small">{{ m.reason ?? $t('common.none') }}</td>
            <td class="num">
              <button v-if="canUnmute(m)" class="btn btn-sm" type="button" :disabled="busy === m.user_id" @click="unmute(m)">
                {{ $t('chat.unmute') }}
              </button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.small {
  font-size: 0.85rem;
}
</style>
