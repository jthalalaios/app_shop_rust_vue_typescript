<script setup lang="ts">
// The chat's "who is here" panel: everyone signed in with the app open, grouped into
// administrators, operators and members. Names and roles only, live over the WebSocket.
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'

import type { OnlineUser, Role } from '@/api/types'
import { formatNumber, t, tn } from '@/i18n'
import { useAuthStore } from '@/stores/auth'
import { usePresenceStore } from '@/stores/presence'

const auth = useAuthStore()
const presence = usePresenceStore()
const query = ref('')

/** Past this many people a filter box helps finding someone */
const FILTER_FROM = 12

let stop: (() => void) | null = null
onMounted(() => (stop = presence.watch()))
onBeforeUnmount(() => stop?.())

interface Group {
  role: Role
  title: string
  users: OnlineUser[]
}

const groups = computed<Group[]>(() => {
  const needle = query.value.trim().toLocaleLowerCase()
  const match = (u: OnlineUser) => !needle || u.name.toLocaleLowerCase().includes(needle)
  const { administrators, operators, members } = presence.groups
  return [
    { role: 'admin' as const, title: t('presence.administrators'), users: administrators.filter(match) },
    { role: 'operator' as const, title: t('presence.operators'), users: operators.filter(match) },
    { role: 'user' as const, title: t('presence.members'), users: members.filter(match) },
  ].filter((g) => g.users.length > 0)
})

const showFilter = computed(() => presence.users.size >= FILTER_FROM || query.value !== '')
const nobodyElse = computed(() => presence.loaded && [...presence.users.keys()].every((id) => id === auth.user?.id))

/** "Maria Papadopoulou" -> "MP", "zoe" -> "Z" */
function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean)
  const letters = parts.length > 1 ? [parts[0]!, parts[parts.length - 1]!] : parts.slice(0, 1)
  return letters.map((p) => [...p][0]!.toLocaleUpperCase()).join('') || '?'
}
</script>

<template>
  <aside class="card online" :aria-label="$t('presence.title')">
    <header class="online-head">
      <h2 class="online-title"><span class="live-dot" aria-hidden="true" />{{ $t('presence.title') }}</h2>
      <span class="badge badge-success" :title="tn('presence.count', presence.total)" :aria-label="tn('presence.count', presence.total)">
        {{ formatNumber(presence.total) }}
      </span>
    </header>

    <div v-if="showFilter" class="filter">
      <label class="sr-only" for="online-filter">{{ $t('presence.filter') }}</label>
      <input id="online-filter" v-model="query" class="input" type="search" :placeholder="$t('presence.filter')" autocomplete="off" />
    </div>

    <div class="online-body">
      <template v-if="!presence.loaded">
        <p v-if="presence.failed" class="muted note">{{ $t('presence.load_failed') }}</p>
        <div v-else class="skeleton-list" aria-hidden="true">
          <div v-for="n in 4" :key="n" class="skeleton row-skeleton" />
        </div>
      </template>

      <template v-else>
        <section v-for="group in groups" :key="group.role" class="group" :aria-label="group.title">
          <h3 class="group-title" :class="`group-${group.role}`">
            <span>{{ group.title }}</span>
            <span class="group-count">{{ formatNumber(group.users.length) }}</span>
          </h3>
          <ul class="people">
            <li v-for="u in group.users" :key="u.id" class="person" :class="{ me: u.id === auth.user?.id }">
              <span class="avatar" :class="`avatar-${u.role}`" aria-hidden="true">
                {{ initials(u.name) }}
                <span class="presence-dot" />
              </span>
              <span class="name" :title="u.name">{{ u.name }}</span>
              <span v-if="u.id === auth.user?.id" class="you">{{ $t('presence.you') }}</span>
            </li>
          </ul>
        </section>

        <p v-if="query && groups.length === 0" class="muted note">{{ $t('presence.no_match', { query }) }}</p>
        <p v-else-if="presence.truncated && !query" class="muted note">{{ $t('presence.more_members') }}</p>
        <p v-if="nobodyElse && !query" class="muted note">{{ $t('presence.alone') }}</p>
      </template>
    </div>
  </aside>
</template>

<style scoped>
.online {
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
}

.online-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 14px 16px;
  border-bottom: 1px solid var(--border);
}

.online-title {
  display: flex;
  align-items: center;
  gap: 8px;
  margin: 0;
  font-size: 1rem;
}

.live-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--success);
  box-shadow: 0 0 0 3px var(--success-soft);
}

.filter {
  padding: 10px 12px 0;
}

.online-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 6px 8px 12px;
}

.group + .group {
  margin-top: 6px;
}

.group-title {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin: 10px 8px 4px;
  font-size: 0.72rem;
  font-weight: 700;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--text-muted);
}

.group-admin {
  color: var(--danger);
}

.group-operator {
  color: var(--info);
}

.group-count {
  min-width: 22px;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--surface-2);
  color: var(--text-muted);
  text-align: center;
  letter-spacing: 0;
}

.people {
  margin: 0;
  padding: 0;
  list-style: none;
}

.person {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  transition: background 0.15s var(--ease);
}

.person:hover {
  background: var(--surface-2);
}

.person.me {
  background: var(--primary-soft);
}

.avatar {
  position: relative;
  display: grid;
  flex: none;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 50%;
  font-size: 0.75rem;
  font-weight: 700;
  background: var(--primary-soft);
  color: var(--primary);
}

.avatar-admin {
  background: var(--danger-soft);
  color: var(--danger);
}

.avatar-operator {
  background: var(--info-soft);
  color: var(--info);
}

.presence-dot {
  position: absolute;
  right: -1px;
  bottom: -1px;
  width: 10px;
  height: 10px;
  border: 2px solid var(--surface);
  border-radius: 50%;
  background: var(--success);
}

.name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  font-size: 0.9rem;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.you {
  flex: none;
  font-size: 0.75rem;
  color: var(--text-muted);
}

.note {
  margin: 12px 8px 0;
  font-size: 0.85rem;
}

.skeleton-list {
  display: grid;
  gap: 10px;
  padding: 10px 8px;
}

.row-skeleton {
  height: 32px;
  border-radius: var(--radius-sm);
}
</style>
