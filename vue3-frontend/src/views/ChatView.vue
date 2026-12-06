<script setup lang="ts">
// The global community chat. One message every N seconds per user (server enforced, shown as a
// countdown here); moderators can mute people right from a message. Beside the room, who is
// online now, grouped into administrators, operators and members.
import { computed, onMounted, ref } from 'vue'

import type { Role } from '@/api/types'
import Composer from '@/components/chat/Composer.vue'
import MessageList from '@/components/chat/MessageList.vue'
import MuteDialog from '@/components/chat/MuteDialog.vue'
import OnlinePanel from '@/components/chat/OnlinePanel.vue'
import type { ChatLine } from '@/components/chat/types'
import { t } from '@/i18n'
import { useAuthStore } from '@/stores/auth'
import { useChatStore } from '@/stores/chat'
import { useRealtimeStore } from '@/stores/realtime'
import { useToastStore } from '@/stores/toast'
import { formatDateTime } from '@/utils/format'

const MAX_CHARS = 500

const auth = useAuthStore()
const chat = useChatStore()
const realtime = useRealtimeStore()
const toast = useToastStore()
const muteTarget = ref<{ id: number; name: string } | null>(null)

onMounted(() => {
  if (!chat.loaded) void chat.load()
})

interface Line extends ChatLine {
  userId: number
}

const lines = computed<Line[]>(() =>
  chat.messages.map((m) => ({
    id: m.id,
    body: m.body,
    created_at: m.created_at,
    author: m.user_name,
    role: m.user_role,
    mine: m.user_id === auth.user?.id,
    userId: m.user_id,
  })),
)

/** Mirrors the API's policy (it decides anyway): operators mute customers, admins mute non-admins */
function canMute(userId: number, role: Role | null): boolean {
  if (!chat.me?.can_moderate || userId === auth.user?.id || !role) return false
  if (auth.user?.role === 'admin') return role !== 'admin'
  return role === 'user'
}

const blockedReason = computed(() => {
  if (!realtime.isOpen) return t('chat.connecting')
  if (chat.muted) return t('chat.mute')
  if (chat.cooldownLeft > 0) return t('chat.cooldown', { seconds: chat.cooldownLeft })
  return null
})

const muteNotice = computed(() => {
  const me = chat.me
  if (!chat.muted || !me) return null
  return me.mute_expires_at ? t('chat.muted_until', { date: formatDateTime(me.mute_expires_at) }) : t('chat.muted')
})

async function loadOlder(): Promise<void> {
  try {
    await chat.loadOlder()
  } catch (err) {
    toast.error(err)
  }
}
</script>

<template>
  <div class="container page">
    <div class="page-head">
      <div>
        <h1>{{ $t('chat.title') }}</h1>
        <p class="muted">{{ $t('chat.lead') }}</p>
      </div>
      <span class="badge" :class="realtime.isOpen ? 'badge-success' : 'badge-warning'" role="status">
        {{ realtime.isOpen ? $t('chat.live') : realtime.status === 'reconnecting' ? $t('chat.offline') : $t('chat.connecting') }}
      </span>
    </div>

    <p v-if="chat.error" class="alert" role="alert">
      {{ chat.error }} <button class="btn btn-sm" type="button" @click="chat.load()">{{ $t('common.retry') }}</button>
    </p>

    <div class="chat-layout">
      <section class="card room">
        <div v-if="chat.loading && !chat.loaded" class="skeleton loading" />
        <MessageList v-else :messages="lines" :empty-text="$t('chat.empty')" :label="$t('chat.title')">
          <template #before>
            <button v-if="chat.hasMore" class="btn btn-ghost btn-sm older" type="button" :disabled="chat.loadingOlder" @click="loadOlder">
              {{ $t('common.load_more') }}
            </button>
          </template>
          <template #actions="{ message }">
            <button
              v-if="canMute(message.userId, message.role)"
              class="btn btn-ghost btn-sm mute"
              type="button"
              @click="muteTarget = { id: message.userId, name: message.author }"
            >
              {{ $t('chat.mute') }}
            </button>
          </template>
        </MessageList>

        <div v-if="muteNotice" class="alert muted-banner" role="status">
          {{ muteNotice }}
          <template v-if="chat.me?.mute_reason"> {{ $t('chat.muted_reason', { reason: chat.me.mute_reason }) }}</template>
        </div>
        <Composer
          :send="chat.send"
          :max-length="MAX_CHARS"
          :placeholder="$t('chat.placeholder')"
          :label="$t('chat.message_label')"
          :blocked-reason="blockedReason"
          :disabled="chat.muted"
        />
      </section>

      <OnlinePanel class="people-panel" />
    </div>

    <MuteDialog :target="muteTarget" @close="muteTarget = null" />
  </div>
</template>

<style scoped>
.chat-layout {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 280px;
  gap: 20px;
  align-items: stretch;
}

.people-panel {
  height: min(70vh, 720px);
  min-height: 420px;
}

/* Narrow screens: the room first, a short scrollable list under it */
@media (max-width: 900px) {
  .chat-layout {
    grid-template-columns: minmax(0, 1fr);
  }

  .people-panel {
    height: auto;
    min-height: 0;
    max-height: 320px;
  }
}

.room {
  display: flex;
  flex-direction: column;
  height: min(70vh, 720px);
  min-height: 420px;
  overflow: hidden;
}

.loading {
  flex: 1;
  margin: 16px;
}

.older {
  align-self: center;
}

.mute {
  padding: 2px 8px;
  font-size: 0.75rem;
}

.muted-banner {
  margin: 0 16px;
}
</style>
