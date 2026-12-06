// Every API endpoint the SPA calls, typed. One place to look when the API changes.

import { API_BASE, http, type Query } from './http'
import type {
  Category,
  ChatHistory,
  Conversation,
  ConversationStatus,
  ConversationWithMessages,
  CreateOrderInput,
  Currency,
  DashboardStats,
  Me,
  Meta,
  Mute,
  MuteListItem,
  NoticeResponse,
  Order,
  OrderStatus,
  Paginated,
  Payment,
  PresenceSnapshot,
  Product,
  ProductInput,
  Profile,
  ProductQuery,
  RefreshReport,
  SyncStatus,
  RegisterResponse,
  Role,
  SupportScope,
  TokenResponse,
  User,
} from './types'
import type { Locale } from '@/i18n'

export const metaApi = {
  get: () => http.get<Meta>('/meta'),
  currencies: () => http.get<Currency[]>('/currencies'),
}

export const authApi = {
  login: (email: string, password: string) =>
    http.post<TokenResponse>('/auth/login', { email, password, device_name: deviceName() }),
  /** `currency`: the guest's display currency becomes the account's (the API falls back to the base) */
  register: (name: string, email: string, password: string, currency?: string) =>
    http.post<RegisterResponse>('/auth/register', { name, email, password, ...(currency ? { currency } : {}) }),
  /** Single use; confirms the address but does not sign in */
  verifyEmail: (token: string) => http.post<NoticeResponse>('/auth/email/verify', { token }),
  /** Always 202 with the same message, whether or not the address has an account */
  resendVerification: (email: string) => http.post<NoticeResponse>('/auth/email/resend', { email }),
  me: () => http.get<Me>('/auth/me'),
  profile: () => http.get<Profile>('/auth/profile'),
  logout: () => http.post<void>('/auth/logout'),
  logoutAll: () => http.post<void>('/auth/logout-all'),
  /** `current_password` is null only for Google accounts setting their first password */
  changePassword: (current_password: string | null, password: string) =>
    http.put<void>('/auth/password', current_password === null ? { password } : { current_password, password }),
  updatePreferences: (changes: { locale?: Locale; currency?: string }) => http.patch<User>('/auth/preferences', changes),

  /** Google sign-in starts with a full-page navigation (cookies + redirects), not fetch */
  googleRedirectUrl: (redirect: string, lang: Locale) =>
    `${API_BASE}/auth/google/redirect?${new URLSearchParams({ redirect, lang }).toString()}`,
  googleExchange: (code: string) =>
    http.post<TokenResponse>('/auth/google/exchange', { code, device_name: `${deviceName()} (Google)` }),
  googleLink: () => http.post<{ url: string }>('/auth/google/link'),
  googleUnlink: () => http.delete<void>('/auth/google'),
}

export const realtimeApi = {
  ticket: () => http.post<{ ticket: string; expires_in: number }>('/realtime/ticket'),
}

export const chatApi = {
  history: (before?: number, limit = 50) => http.get<ChatHistory>('/chat/messages', { before, limit }),
  presence: () => http.get<PresenceSnapshot>('/chat/presence'),
  mutes: () => http.get<MuteListItem[]>('/chat/mutes'),
  mute: (user_id: number, minutes: number | null, reason: string | null) =>
    http.post<Mute>('/chat/mutes', { user_id, minutes, reason }),
  unmute: (userId: number) => http.delete<void>(`/chat/mutes/${userId}`),
}

export const supportApi = {
  list: (query: { page?: number; per_page?: number; scope?: SupportScope; status?: ConversationStatus }) =>
    http.get<Paginated<Conversation>>('/support/conversations', query),
  open: (order_id: number, message: string) => http.post<ConversationWithMessages>('/support/conversations', { order_id, message }),
  get: (id: number) => http.get<ConversationWithMessages>(`/support/conversations/${id}`),
  accept: (id: number) => http.post<ConversationWithMessages>(`/support/conversations/${id}/accept`),
  close: (id: number) => http.post<Conversation>(`/support/conversations/${id}/close`),
}

export const catalogApi = {
  categories: () => http.get<Category[]>('/categories'),
  products: (query: ProductQuery, signal?: AbortSignal) => http.get<Paginated<Product>>('/products', query as Query, signal),
  product: (id: number) => http.get<Product>(`/products/${id}`),
}

export const ordersApi = {
  create: (input: CreateOrderInput, idempotencyKey: string) =>
    http.post<Order>('/orders', input, { 'Idempotency-Key': idempotencyKey }),
  list: (query: { page?: number; status?: OrderStatus }) => http.get<Paginated<Order>>('/orders', query),
  get: (id: number) => http.get<Order>(`/orders/${id}`),
  cancel: (id: number) => http.post<Order>(`/orders/${id}/cancel`),
}

export const paymentsApi = {
  /** Starts paying the order, or resumes (and refreshes) its payment: safe to repeat */
  start: (orderId: number) => http.post<Payment>(`/orders/${orderId}/payment`),
  /** The order's latest payment (404: none yet) */
  get: (orderId: number) => http.get<Payment>(`/orders/${orderId}/payment`),
}

export const adminApi = {
  dashboard: () => http.get<DashboardStats>('/admin/dashboard'),

  products: (query: ProductQuery, signal?: AbortSignal) => http.get<Paginated<Product>>('/admin/products', query as Query, signal),
  product: (id: number) => http.get<Product>(`/admin/products/${id}`),
  createProduct: (input: ProductInput) => http.post<Product>('/admin/products', input),
  updateProduct: (id: number, input: ProductInput) => http.put<Product>(`/admin/products/${id}`, input),
  deleteProduct: (id: number) => http.delete<void>(`/admin/products/${id}`),

  categories: () => http.get<Category[]>('/admin/categories'),
  createCategory: (name: string) => http.post<Category>('/admin/categories', { name }),
  updateCategory: (id: number, name: string) => http.put<Category>(`/admin/categories/${id}`, { name }),
  deleteCategory: (id: number) => http.delete<void>(`/admin/categories/${id}`),

  orders: (query: { page?: number; status?: OrderStatus; email?: string }, signal?: AbortSignal) =>
    http.get<Paginated<Order>>('/admin/orders', query, signal),
  order: (id: number) => http.get<Order>(`/admin/orders/${id}`),
  setOrderStatus: (id: number, status: OrderStatus) => http.patch<Order>(`/admin/orders/${id}/status`, { status }),

  currencies: () => http.get<Currency[]>('/admin/currencies'),
  setCurrencyActive: (code: string, is_active: boolean) => http.patch<Currency>(`/admin/currencies/${code}`, { is_active }),
  refreshRates: () => http.post<RefreshReport>('/admin/currencies/refresh'),
  currencySync: () => http.get<SyncStatus>('/admin/currencies/sync'),

  users: (query: { page?: number; search?: string; role?: Role; is_active?: boolean }, signal?: AbortSignal) =>
    http.get<Paginated<User>>('/admin/users', query, signal),
  updateUser: (id: number, changes: { role?: Role; is_active?: boolean }) => http.patch<User>(`/admin/users/${id}`, changes),
}

/** Human label for the token list ("Firefox on Linux"); never sent anywhere else */
function deviceName(): string {
  const ua = navigator.userAgent
  const browser = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : 'Browser'
  const os = /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iOS' : /Windows/.test(ua) ? 'Windows' : /Mac OS/.test(ua) ? 'macOS' : /Linux/.test(ua) ? 'Linux' : 'device'
  return `${browser} on ${os}`
}
