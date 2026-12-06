// The live connection as application state: its status for the UI, and its lifecycle.
//
// The transport (src/realtime/socket.ts: frames, reconnects, heartbeats) stays a plain module;
// this store is what the rest of the app uses. One connection while signed in; chat and support
// subscribe to it; new exchange rates and resyncs reload the currencies at once.
import { defineStore } from 'pinia'
import { computed, watch } from 'vue'

import { ApiError } from '@/api/http'
import { locale } from '@/i18n'
import * as socket from '@/realtime/socket'
import { useAuthStore } from '@/stores/auth'
import { useChatStore } from '@/stores/chat'
import { useCurrencyStore } from '@/stores/currency'
import { usePresenceStore } from '@/stores/presence'
import { useSupportStore } from '@/stores/support'

export const useRealtimeStore = defineStore('realtime', () => {
  const status = computed(() => socket.status.value)
  const hello = computed(() => socket.hello.value)
  const isOpen = computed(() => status.value === 'open')

  let bound = false

  /** Wires the connection to the session; once, at startup */
  function bind(): void {
    if (bound) return
    bound = true
    const auth = useAuthStore()
    const currency = useCurrencyStore()
    const chat = useChatStore()
    const presence = usePresenceStore()
    const support = useSupportStore()

    // Prices follow the rate checkout will charge (guests reload on the currency store's timer)
    socket.on('currencies.updated', () => void currency.refresh())
    socket.on('system.resync', () => void currency.refresh())

    chat.bind()
    presence.bind()
    support.bind()

    // Server-sent messages follow the connection's language
    watch(locale, () => socket.restart())

    watch(
      () => auth.isAuthenticated,
      (signedIn) => {
        if (signedIn) {
          socket.start({
            verifySession: async () => {
              try {
                await auth.refreshUser()
                return true
              } catch (err) {
                // 401 has already ended the session; offline keeps it for the next attempt
                return !(err instanceof ApiError && err.status === 401)
              }
            },
            sessionChanged: () => auth.refreshUser(),
          })
        } else {
          socket.stop()
          chat.reset()
          presence.reset()
          support.reset()
        }
      },
      { immediate: true },
    )
  }

  return { status, hello, isOpen, bind, watchConversation: socket.watchConversation }
})
