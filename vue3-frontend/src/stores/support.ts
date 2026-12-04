// Order support: conversations, their live messages, and (for staff) the waiting queue with
// live notifications. HTTP for state, the WebSocket for messages and pushes.

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { supportApi } from '@/api'
import type { Conversation, ConversationWithMessages, SupportMessage } from '@/api/types'
import { Permission } from '@/auth/permissions'
import { t } from '@/i18n'
import * as socket from '@/realtime/socket'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'

const LIST_SIZE = 100

function upsert(list: Conversation[], conversation: Conversation): Conversation[] {
  const index = list.findIndex((c) => c.id === conversation.id)
  if (index === -1) return [conversation, ...list]
  const copy = list.slice()
  copy[index] = conversation
  return copy
}

export const useSupportStore = defineStore('support', () => {
  /** Conversations currently open in a view, with their messages */
  const threads = ref<Record<number, ConversationWithMessages>>({})
  /** Customer: their conversations. Staff: the ones they handle. */
  const mine = ref<Conversation[]>([])
  /** Staff only: waiting customers, oldest first */
  const queue = ref<Conversation[]>([])
  const notificationsAllowed = ref(typeof Notification !== 'undefined' && Notification.permission === 'granted')
  let bound = false

  const waitingCount = computed(() => queue.value.length)

  function isStaff(): boolean {
    return useAuthStore().can(Permission.SupportManage)
  }

  function applyConversation(conversation: Conversation): void {
    const thread = threads.value[conversation.id]
    if (thread) threads.value[conversation.id] = { ...thread, ...conversation }
    const me = useAuthStore().user?.id
    if (conversation.customer_id === me || conversation.operator_id === me) mine.value = upsert(mine.value, conversation)
    if (isStaff()) {
      queue.value =
        conversation.status === 'waiting'
          ? queue.value.some((c) => c.id === conversation.id)
            ? queue.value.map((c) => (c.id === conversation.id ? conversation : c))
            : [...queue.value, conversation]
          : queue.value.filter((c) => c.id !== conversation.id)
    }
  }

  function appendMessage(message: SupportMessage): void {
    const thread = threads.value[message.conversation_id]
    if (!thread || thread.messages.some((m) => m.id === message.id)) return
    thread.messages.push(message)
  }

  async function loadMine(): Promise<void> {
    const scope = isStaff() ? 'mine' : 'own'
    mine.value = (await supportApi.list({ scope, per_page: LIST_SIZE })).data
  }

  async function loadQueue(): Promise<void> {
    if (!isStaff()) return
    queue.value = (await supportApi.list({ scope: 'queue', per_page: LIST_SIZE })).data
  }

  async function loadThread(id: number): Promise<ConversationWithMessages> {
    const thread = await supportApi.get(id)
    threads.value[id] = thread
    return thread
  }

  /** Customer: opens (or continues) a conversation about an order */
  async function open(orderId: number, message: string): Promise<ConversationWithMessages> {
    const thread = await supportApi.open(orderId, message)
    threads.value[thread.id] = thread
    applyConversation(thread)
    socket.addParticipation(thread.id)
    return thread
  }

  async function accept(id: number): Promise<ConversationWithMessages> {
    try {
      const thread = await supportApi.accept(id)
      threads.value[id] = thread
      applyConversation(thread)
      socket.addParticipation(id)
      return thread
    } catch (err) {
      // Someone else was faster (or the customer left): the queue is out of date
      void loadQueue().catch(() => {})
      throw err
    }
  }

  async function close(id: number): Promise<void> {
    applyConversation(await supportApi.close(id))
  }

  async function send(conversationId: number, body: string): Promise<void> {
    const message = await socket.request<SupportMessage>({ type: 'support.send', conversation_id: conversationId, body })
    appendMessage(message)
  }

  async function enableNotifications(): Promise<boolean> {
    if (typeof Notification === 'undefined') return false
    notificationsAllowed.value = (await Notification.requestPermission()) === 'granted'
    return notificationsAllowed.value
  }

  function notifyRequest(conversation: Conversation): void {
    const text = t('support.new_request', { name: conversation.customer_name, order: conversation.order_id })
    useToastStore().push(text, 'info', 10_000, { label: t('support.open_desk'), to: `/admin/support?c=${conversation.id}` })
    if (notificationsAllowed.value && document.visibilityState !== 'visible') {
      try {
        const n = new Notification(t('support.notification_title'), { body: text, tag: `support-${conversation.id}` })
        n.onclick = () => {
          window.focus()
          window.location.assign(`/admin/support?c=${conversation.id}`)
        }
      } catch {
        /* some browsers only allow notifications from a service worker */
      }
    }
  }

  /** Live updates; bound once for the app's lifetime */
  function bind(): void {
    if (bound) return
    bound = true
    const toast = useToastStore()

    socket.on('hello', () => {
      if (isStaff()) void loadQueue().catch(() => {})
      else queue.value = []
    })
    socket.on('support.requested', (conversation) => {
      applyConversation(conversation)
      if (isStaff() && conversation.customer_id !== useAuthStore().user?.id) notifyRequest(conversation)
    })
    socket.on('support.accepted', (conversation) => {
      const wasWaiting = threads.value[conversation.id]?.status === 'waiting'
      applyConversation(conversation)
      if (conversation.customer_id === useAuthStore().user?.id && conversation.operator_name && wasWaiting) {
        toast.push(t('support.operator_joined', { name: conversation.operator_name }), 'success')
      }
    })
    socket.on('support.closed', applyConversation)
    socket.on('support.message', appendMessage)
    socket.on('system.resync', () => {
      void loadQueue().catch(() => {})
      for (const id of Object.keys(threads.value)) void loadThread(Number(id)).catch(() => {})
    })
  }

  function forget(id: number): void {
    delete threads.value[id]
  }

  function reset(): void {
    threads.value = {}
    mine.value = []
    queue.value = []
  }

  return {
    threads,
    mine,
    queue,
    waitingCount,
    notificationsAllowed,
    loadMine,
    loadQueue,
    loadThread,
    open,
    accept,
    close,
    send,
    enableNotifications,
    bind,
    forget,
    reset,
  }
})
