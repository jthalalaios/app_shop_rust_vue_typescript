// The app's single WebSocket: global chat, support conversations, live notifications.
//
// * Authentication: a short-lived single-use ticket from POST /realtime/ticket (the bearer token
//   never appears in a URL, where proxies and logs would keep it).
// * Requests carry a `ref`; the server answers with `ack` or `error` for that ref, which settles
//   the promise returned by request(). Errors become the same ApiError the HTTP client throws.
// * Reconnects with exponential backoff and jitter. After a reconnect, `system.resync` is emitted
//   locally: events may have been missed, so stores refetch.
// * Close codes: 4001 session ended (verify the session; sign-out if it is gone),
//   4002 session changed (role or status: refresh permissions, reconnect), 1013 server busy.

import { ref } from 'vue'

import { realtimeApi } from '@/api'
import { API_BASE, ApiError } from '@/api/http'
import type { ChatMessage, Conversation, OnlineUser, OrderStatus, PaymentStatus, Role, SupportMessage } from '@/api/types'
import type { Permission } from '@/auth/permissions'
import { locale, t } from '@/i18n'

export interface Hello {
  user: { id: number; name: string; role: Role }
  permissions: Permission[]
  chat_cooldown_seconds: number
  conversations: number[]
  server_time: string
}

/** Server-pushed events and their payloads */
export interface EventMap {
  hello: Hello
  'chat.message': ChatMessage
  'chat.muted': { expires_at: string | null; reason: string | null }
  'chat.unmuted': Record<string, never>
  'support.requested': Conversation
  'support.accepted': Conversation
  'support.closed': Conversation
  'support.message': SupportMessage
  'session.revoked': { all: boolean; token_ids: number[]; except: number | null }
  'session.changed': Record<string, never>
  'system.resync': Record<string, never>
  /** The hourly job (or an administrator) changed rates or offered currencies */
  'currencies.updated': Record<string, never>
  /** Someone came online (or reconnected with a new name or role) */
  'presence.joined': OnlineUser
  /** Someone's last open tab closed */
  'presence.left': { id: number }
  /** One of this user's orders changed status (staff, another tab, or cancelled unpaid) */
  'order.updated': { order_id: number; status: OrderStatus }
  /** One of this user's payments moved (paid, declined, refunded) */
  'payment.updated': { order_id: number; payment_id: number; status: PaymentStatus; order_status: OrderStatus }
}
export type EventType = keyof EventMap

export type ClientFrame =
  | { type: 'chat.send'; body: string }
  | { type: 'support.send'; conversation_id: number; body: string }
  | { type: 'support.join'; conversation_id: number }
  | { type: 'support.leave'; conversation_id: number }
  | { type: 'ping' }

export type SocketStatus = 'idle' | 'connecting' | 'open' | 'reconnecting'

interface ErrorFrame {
  type: 'error'
  ref: string | null
  status: number
  error: { message: string; code?: string; retry_after?: number; errors?: Record<string, string[]> }
}

interface Pending {
  resolve: (data: unknown) => void
  reject: (err: ApiError) => void
  timer: ReturnType<typeof setTimeout>
}

export interface SocketHooks {
  /** 4001: is the session still valid? (false: the app signs out, the socket stops) */
  verifySession: () => Promise<boolean>
  /** 4002: role or status changed; refresh the user before reconnecting */
  sessionChanged: () => Promise<void>
}

const REQUEST_TIMEOUT_MS = 10_000
const HEARTBEAT_MS = 30_000
const MAX_BACKOFF_MS = 30_000

const CLOSE_SESSION_ENDED = 4001
const CLOSE_SESSION_CHANGED = 4002

export const status = ref<SocketStatus>('idle')
export const hello = ref<Hello | null>(null)

let ws: WebSocket | null = null
/** Bumped on every (re)start: callbacks of an older socket are ignored */
let generation = 0
let running = false
let attempts = 0
let everConnected = false
let reconnectTimer: ReturnType<typeof setTimeout> | undefined
let heartbeat: ReturnType<typeof setInterval> | undefined
let seq = 0
let hooks: SocketHooks | null = null
const pending = new Map<string, Pending>()
const listeners = new Map<EventType, Set<(data: never) => void>>()
/** Conversations a view is showing: re-joined after every reconnect (ref-counted) */
const watched = new Map<number, number>()

/** Subscribes to a server event; returns the unsubscribe function */
export function on<K extends EventType>(type: K, handler: (data: EventMap[K]) => void): () => void {
  let set = listeners.get(type)
  if (!set) listeners.set(type, (set = new Set()))
  set.add(handler as (data: never) => void)
  return () => set.delete(handler as (data: never) => void)
}

function emit<K extends EventType>(type: K, data: EventMap[K]): void {
  for (const handler of listeners.get(type) ?? []) {
    try {
      ;(handler as (d: EventMap[K]) => void)(data)
    } catch (err) {
      // One broken listener must not starve the others
      console.error(`realtime listener for ${type} failed`, err)
    }
  }
}

function offlineError(): ApiError {
  return new ApiError(0, t('chat.offline'), {}, null, 'offline')
}

function rejectAll(): void {
  for (const [, p] of pending) {
    clearTimeout(p.timer)
    p.reject(offlineError())
  }
  pending.clear()
}

function socketUrl(ticket: string): string {
  const url = new URL(`${API_BASE}/ws`, window.location.href)
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
  url.searchParams.set('ticket', ticket)
  url.searchParams.set('lang', locale.value)
  return url.toString()
}

function scheduleReconnect(delay?: number): void {
  if (!running) return
  clearTimeout(reconnectTimer)
  status.value = 'reconnecting'
  // 1s, 2s, 4s ... 30s, with jitter so a restarted server is not hit by everyone at once
  const backoff = delay ?? Math.min(MAX_BACKOFF_MS, 1000 * 2 ** attempts) * (0.5 + Math.random() / 2)
  attempts++
  reconnectTimer = setTimeout(() => void connect(), backoff)
}

async function connect(): Promise<void> {
  if (!running) return
  const mine = ++generation
  clearTimeout(reconnectTimer)
  status.value = everConnected ? 'reconnecting' : 'connecting'

  let ticket: string
  try {
    ticket = (await realtimeApi.ticket()).ticket
  } catch (err) {
    if (mine !== generation) return
    // 401: the HTTP client already ended the session, which stops this socket
    if (err instanceof ApiError && err.status === 401) return
    scheduleReconnect(err instanceof ApiError && err.retryAfter ? err.retryAfter * 1000 : undefined)
    return
  }
  if (mine !== generation || !running) return

  let socket: WebSocket
  try {
    socket = new WebSocket(socketUrl(ticket))
  } catch {
    scheduleReconnect()
    return
  }
  ws = socket

  socket.onmessage = (event) => {
    if (mine !== generation) return
    onFrame(event.data)
  }
  socket.onclose = (event) => {
    if (mine !== generation) return
    void onClose(event.code)
  }
  // onerror is always followed by onclose, which handles it
}

function onFrame(raw: unknown): void {
  if (typeof raw !== 'string') return
  let frame: { type?: string; ref?: string | null; data?: unknown }
  try {
    frame = JSON.parse(raw) as typeof frame
  } catch {
    return
  }

  switch (frame.type) {
    case 'hello': {
      const data = frame.data as Hello
      const reconnected = everConnected
      hello.value = data
      status.value = 'open'
      attempts = 0
      everConnected = true
      startHeartbeat()
      // The server joined the user's open conversations; join the others a view is showing
      for (const id of watched.keys()) {
        if (!data.conversations.includes(id)) void request({ type: 'support.join', conversation_id: id }).catch(() => {})
      }
      emit('hello', data)
      if (reconnected) emit('system.resync', {})
      return
    }
    case 'ack':
    case 'pong': {
      settle(frame.ref ?? null, (p) => p.resolve(frame.data))
      return
    }
    case 'error': {
      const e = frame as ErrorFrame
      const err = new ApiError(e.status, e.error.message, e.error.errors ?? {}, e.error.retry_after ?? null, e.error.code ?? null)
      if (!settle(e.ref, (p) => p.reject(err))) console.warn('realtime error', e.status, e.error.message)
      return
    }
    default:
      if (frame.type) emit(frame.type as EventType, frame.data as never)
  }
}

function settle(reference: string | null, action: (p: Pending) => void): boolean {
  if (!reference) return false
  const p = pending.get(reference)
  if (!p) return false
  pending.delete(reference)
  clearTimeout(p.timer)
  action(p)
  return true
}

async function onClose(code: number): Promise<void> {
  ws = null
  stopHeartbeat()
  rejectAll()
  if (!running) {
    status.value = 'idle'
    return
  }
  status.value = 'reconnecting'

  if (code === CLOSE_SESSION_ENDED) {
    const valid = await (hooks?.verifySession() ?? Promise.resolve(false))
    if (!valid) {
      stop()
      return
    }
  } else if (code === CLOSE_SESSION_CHANGED) {
    await hooks?.sessionChanged().catch(() => {})
    if (running) scheduleReconnect(250)
    return
  }
  scheduleReconnect()
}

function startHeartbeat(): void {
  stopHeartbeat()
  // Detects connections that died silently (sleeping laptop, dropped NAT mapping)
  heartbeat = setInterval(() => {
    request({ type: 'ping' }).catch(() => ws?.close())
  }, HEARTBEAT_MS)
}

function stopHeartbeat(): void {
  clearInterval(heartbeat)
  heartbeat = undefined
}

/** Sends a frame and waits for its ack (resolves with the ack data) or error (rejects) */
export function request<T = unknown>(frame: ClientFrame): Promise<T> {
  const socket = ws
  if (!socket || socket.readyState !== WebSocket.OPEN || status.value !== 'open') return Promise.reject(offlineError())
  const reference = `r${++seq}`
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(reference)
      reject(new ApiError(0, t('errors.timeout'), {}, null, 'timeout'))
    }, REQUEST_TIMEOUT_MS)
    pending.set(reference, { resolve: resolve as (data: unknown) => void, reject, timer })
    try {
      socket.send(JSON.stringify({ ...frame, ref: reference }))
    } catch {
      settle(reference, (p) => p.reject(offlineError()))
    }
  })
}

/** A view shows this conversation: receive its messages (also after reconnects) */
export function watchConversation(id: number): () => void {
  watched.set(id, (watched.get(id) ?? 0) + 1)
  if (status.value === 'open') void request({ type: 'support.join', conversation_id: id }).catch(() => {})
  let released = false
  return () => {
    if (released) return
    released = true
    const count = (watched.get(id) ?? 1) - 1
    if (count > 0) {
      watched.set(id, count)
      return
    }
    watched.delete(id)
    // Participants of an open conversation stay subscribed (notifications); others leave
    const participant = hello.value?.conversations.includes(id)
    if (!participant && status.value === 'open') void request({ type: 'support.leave', conversation_id: id }).catch(() => {})
  }
}

/** Remember a conversation the user now takes part in (opened or accepted after hello) */
export function addParticipation(id: number): void {
  if (hello.value && !hello.value.conversations.includes(id)) hello.value.conversations.push(id)
  if (status.value === 'open') void request({ type: 'support.join', conversation_id: id }).catch(() => {})
}

function onOnline(): void {
  if (running && status.value !== 'open') {
    attempts = 0
    void connect()
  }
}

function onVisible(): void {
  if (document.visibilityState === 'visible') onOnline()
}

export function start(h: SocketHooks): void {
  hooks = h
  if (running) return
  running = true
  attempts = 0
  everConnected = false
  window.addEventListener('online', onOnline)
  document.addEventListener('visibilitychange', onVisible)
  void connect()
}

export function stop(): void {
  running = false
  generation++
  clearTimeout(reconnectTimer)
  stopHeartbeat()
  window.removeEventListener('online', onOnline)
  document.removeEventListener('visibilitychange', onVisible)
  const socket = ws
  ws = null
  rejectAll()
  socket?.close(1000)
  hello.value = null
  status.value = 'idle'
}

/** Reconnect now (the language changed: server messages follow the connection's language) */
export function restart(): void {
  if (!running) return
  const socket = ws
  ws = null
  generation++
  stopHeartbeat()
  rejectAll()
  socket?.close(1000)
  attempts = 0
  void connect()
}
