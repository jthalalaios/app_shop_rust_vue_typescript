// Who is online, for the chat's side panel: a snapshot over HTTP, then live joins and leaves over
// the WebSocket. Events from different API replicas can race (a leave overtaking a join), so the
// snapshot is re-read every minute while someone is looking, and after any reconnect.

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { chatApi } from '@/api'
import type { OnlineUser } from '@/api/types'
import * as socket from '@/realtime/socket'

/** Matches the server's staleness window: a crashed replica's users drop out within it */
const REFRESH_MS = 60_000

const byName = (a: OnlineUser, b: OnlineUser): number =>
  a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }) || a.id - b.id

export const usePresenceStore = defineStore('presence', () => {
  const users = ref(new Map<number, OnlineUser>())
  /** Everyone online, including members beyond the listed ones */
  const total = ref(0)
  const truncated = ref(false)
  const loaded = ref(false)
  const failed = ref(false)
  let viewers = 0
  let timer: ReturnType<typeof setInterval> | undefined
  let inflight: Promise<void> | null = null
  let bound = false

  const groups = computed(() => {
    const all = [...users.value.values()].sort(byName)
    return {
      administrators: all.filter((u) => u.role === 'admin'),
      operators: all.filter((u) => u.role === 'operator'),
      members: all.filter((u) => u.role === 'user'),
    }
  })

  /** One request at a time; a late answer never overwrites a newer one */
  function load(): Promise<void> {
    inflight ??= (async () => {
      try {
        const snapshot = await chatApi.presence()
        users.value = new Map([...snapshot.administrators, ...snapshot.operators, ...snapshot.members].map((u) => [u.id, u]))
        total.value = snapshot.total
        truncated.value = snapshot.members_truncated
        loaded.value = true
        failed.value = false
      } catch {
        // Keep showing the last list; the next refresh tries again
        failed.value = !loaded.value
      } finally {
        inflight = null
      }
    })()
    return inflight
  }

  /** The panel is on screen: keep the list fresh until the returned function is called */
  function watch(): () => void {
    viewers += 1
    if (viewers === 1) {
      void load()
      timer = setInterval(() => {
        if (document.visibilityState === 'visible') void load()
      }, REFRESH_MS)
    }
    let stopped = false
    return () => {
      if (stopped) return
      stopped = true
      viewers -= 1
      if (viewers === 0) {
        clearInterval(timer)
        timer = undefined
      }
    }
  }

  /** Live updates; bound once for the app's lifetime */
  function bind(): void {
    if (bound) return
    bound = true
    socket.on('presence.joined', (user) => {
      if (!loaded.value) return
      if (!users.value.has(user.id)) total.value += 1
      // A repeated join carries the latest name and role
      users.value.set(user.id, user)
    })
    socket.on('presence.left', ({ id }) => {
      if (!loaded.value) return
      // Not listed (beyond the members cap) but counted all the same
      if (users.value.delete(id) || truncated.value) total.value = Math.max(0, total.value - 1)
    })
    // Reconnected: whatever happened meanwhile was missed
    socket.on('hello', () => {
      if (viewers > 0) void load()
    })
    socket.on('system.resync', () => {
      if (viewers > 0) void load()
    })
  }

  /** Signed out: the list is for signed-in people only */
  function reset(): void {
    users.value = new Map()
    total.value = 0
    truncated.value = false
    loaded.value = false
    failed.value = false
  }

  return { users, total, truncated, loaded, failed, groups, load, watch, bind, reset }
})
