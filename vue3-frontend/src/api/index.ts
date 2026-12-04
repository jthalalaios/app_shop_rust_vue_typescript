// Every API endpoint the SPA calls, typed. One place to look when the API changes.

import { http, type Query } from './http'
import type {
  Category,
  CreateOrderInput,
  DashboardStats,
  Me,
  Order,
  OrderStatus,
  Paginated,
  Product,
  ProductInput,
  ProductQuery,
  Role,
  TokenResponse,
  User,
} from './types'

export const authApi = {
  login: (email: string, password: string) =>
    http.post<TokenResponse>('/auth/login', { email, password, device_name: deviceName() }),
  register: (name: string, email: string, password: string) =>
    http.post<TokenResponse>('/auth/register', { name, email, password }),
  me: () => http.get<Me>('/auth/me'),
  profile: () => http.get<User>('/auth/profile'),
  logout: () => http.post<void>('/auth/logout'),
  logoutAll: () => http.post<void>('/auth/logout-all'),
  changePassword: (current_password: string, password: string) => http.put<void>('/auth/password', { current_password, password }),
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

export const adminApi = {
  dashboard: () => http.get<DashboardStats>('/admin/dashboard'),

  products: (query: ProductQuery, signal?: AbortSignal) => http.get<Paginated<Product>>('/admin/products', query as Query, signal),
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
