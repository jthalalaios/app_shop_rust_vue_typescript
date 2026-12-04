// Global chat: history over HTTP, live messages and posting over the WebSocket.
// The server enforces the cooldown and mutes; this store mirrors them so the UI can explain
// (countdown, muted banner) instead of letting people type into a wall.

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { chatApi } from '@/api'
import { ApiError } from '@/api/http'
import type { ChatMessage, ChatStatus, Mute } from '@/api/types'
import { t } from '@/i18n'
import * as socket from '@/realtime/socket'
import { useToastStore } from '@/stores/toast'

/** Messages kept in memory; older ones are dropped (and can be loaded again) */
const MAX_MESSAGES = 400

export const useChatStore = defineStore('chat', () => {
  const messages = ref<ChatMessage[]>([])
  const hasMore = ref(false)
  const me = ref<ChatStatus | null>(null)
  const loaded = ref(false)
  const loading = ref(false)
  const loadingOlder = ref(false)
  const error = ref<string | null>(null)
  /** Epoch ms when the next message is allowed */
  const cooldownUntil = ref(0)
  const now = ref(Date.now())
  let ticker: ReturnType<typeof setInterval> | undefined
  let bound = false

  const cooldownLeft = computed(() => Math.max(0, Math.ceil((cooldownUntil.value - now.value) / 1000)))
  const muted = computed(() => {
    if (!me.value?.muted) return false
    const until = me.value.mute_expires_at
    return until === null || new Date(until).getTime() > now.value
  })

  function tick(): void {
    now.value = Date.now()
    // Runs only while a countdown or a timed mute is showing
    if (cooldownLeft.value === 0 && !(muted.value && me.value?.mute_expires_at)) {
      clearInterval(ticker)
      ticker = undefined
    }
  }

  function startTicker(): void {
    now.value = Date.now()
    ticker ??= setInterval(tick, 250)
  }

  function startCooldown(seconds: number): void {
    cooldownUntil.value = Date.now() + seconds * 1000
    startTicker()
  }

  function append(message: ChatMessage): void {
    if (messages.value.some((m) => m.id === message.id)) return
    // Usually last; insert in id order in case acks and broadcasts cross
    const index = messages.value.findIndex((m) => m.id > message.id)
    if (index === -1) messages.value.push(message)
    else messages.value.splice(index, 0, message)
    if (messages.value.length > MAX_MESSAGES) {
      messages.value.splice(0, messages.value.length - MAX_MESSAGES)
      hasMore.value = true
    }
  }

  function applyStatus(status: ChatStatus): void {
    me.value = status
    if (status.mute_expires_at) startTicker()
  }

  async function load(): Promise<void> {
    loading.value = true
    error.value = null
    try {
      const history = await chatApi.history()
      messages.value = history.data
      hasMore.value = history.has_more
      applyStatus(history.me)
      loaded.value = true
    } catch (err) {
      error.value = err instanceof ApiError ? err.display : t('chat.load_failed')
    } finally {
      loading.value = false
    }
  }

  async function loadOlder(): Promise<void> {
    const first = messages.value[0]
    if (!first || loadingOlder.value) return
    loadingOlder.value = true
    try {
      const history = await chatApi.history(first.id)
      const known = new Set(messages.value.map((m) => m.id))
      messages.value = [...history.data.filter((m) => !known.has(m.id)), ...messages.value]
      hasMore.value = history.has_more
    } finally {
      loadingOlder.value = false
    }
  }

  /** Posts a message; rejects with the server's (translated) reason */
  async function send(body: string): Promise<void> {
    try {
      const message = await socket.request<ChatMessage>({ type: 'chat.send', body })
      append(message)
      startCooldown(me.value?.cooldown_seconds ?? socket.hello.value?.chat_cooldown_seconds ?? 10)
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.status === 429 && err.retryAfter) startCooldown(err.retryAfter)
        // Muted meanwhile (or the notice was missed): refresh the banner
        if (err.status === 403) void chatApi.history(undefined, 1).then((h) => applyStatus(h.me)).catch(() => {})
      }
      throw err
    }
  }

  async function mute(userId: number, minutes: number | null, reason: string | null): Promise<Mute> {
    return chatApi.mute(userId, minutes, reason)
  }

  async function unmute(userId: number): Promise<void> {
    await chatApi.unmute(userId)
  }

  /** Live updates; bound once for the app's lifetime */
  function bind(): void {
    if (bound) return
    bound = true
    const toast = useToastStore()
    socket.on('chat.message', (message) => {
      if (loaded.value) append(message)
    })
    socket.on('chat.muted', ({ expires_at, reason }) => {
      applyStatus({ ...(me.value ?? defaultStatus()), muted: true, mute_expires_at: expires_at, mute_reason: reason })
      toast.push(t('chat.muted_now'), 'error', 6000)
    })
    socket.on('chat.unmuted', () => {
      if (me.value) me.value = { ...me.value, muted: false, mute_expires_at: null, mute_reason: null }
      toast.push(t('chat.unmuted_now'), 'success')
    })
    socket.on('system.resync', () => {
      if (loaded.value) void load()
    })
  }

  function defaultStatus(): ChatStatus {
    return {
      muted: false,
      mute_expires_at: null,
      mute_reason: null,
      cooldown_seconds: socket.hello.value?.chat_cooldown_seconds ?? 10,
      can_moderate: false,
    }
  }

  /** Signed out: forget everything personal */
  function reset(): void {
    messages.value = []
    hasMore.value = false
    me.value = null
    loaded.value = false
    cooldownUntil.value = 0
  }

  return {
    messages,
    hasMore,
    me,
    loaded,
    loading,
    loadingOlder,
    error,
    cooldownLeft,
    muted,
    load,
    loadOlder,
    send,
    mute,
    unmute,
    bind,
    reset,
  }
})
