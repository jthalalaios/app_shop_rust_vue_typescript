// Mirrors the Rust API resources (rust-api/src/http/resources, models). Money is integer cents.

import type { Permission } from '@/auth/permissions'

export type Role = 'user' | 'operator' | 'admin'
export const ROLES: readonly Role[] = ['user', 'operator', 'admin']

export type OrderStatus = 'pending' | 'paid' | 'shipped' | 'delivered' | 'cancelled'
export const ORDER_STATUSES: readonly OrderStatus[] = ['pending', 'paid', 'shipped', 'delivered', 'cancelled']

/** Mirrors OrderStatus::can_become in the API (the API enforces it; this only drives the UI) */
export const NEXT_STATUSES: Record<OrderStatus, OrderStatus[]> = {
  pending: ['paid', 'cancelled'],
  paid: ['shipped', 'cancelled'],
  shipped: ['delivered'],
  delivered: [],
  cancelled: [],
}

export interface PageMeta {
  current_page: number
  per_page: number
  total: number
  last_page: number
  from: number | null
  to: number | null
}

export interface Paginated<T> {
  data: T[]
  meta: PageMeta
}

export interface Me {
  id: number
  name: string
  email: string
  role: Role
  permissions: Permission[]
  token_expires_at: string
}

export interface User {
  id: number
  name: string
  email: string
  role: Role
  permissions: Permission[]
  is_active: boolean
  last_login_at: string | null
  created_at: string
  updated_at: string
}

export interface TokenResponse {
  token: string
  token_type: 'Bearer'
  expires_at: string
  user: User
}

export interface Category {
  id: number
  name: string
  slug: string
  product_count: number
  created_at: string
}

export interface Product {
  id: number
  name: string
  slug: string
  description: string
  price_cents: number
  stock: number
  image_url: string | null
  is_active: boolean
  category_id: number
  category_name: string
  category_slug: string
  created_at: string
  updated_at: string
}

export type ProductSort = 'newest' | 'price_asc' | 'price_desc' | 'name'

export interface ProductQuery {
  page?: number
  per_page?: number
  search?: string
  category_id?: number
  min_price?: number
  max_price?: number
  in_stock?: boolean
  sort?: ProductSort
  status?: 'active' | 'inactive' | 'all'
}

export interface ProductInput {
  category_id: number
  name: string
  description: string
  price_cents: number
  stock: number
  image_url: string | null
  is_active: boolean
}

export interface OrderItem {
  id: number
  product_id: number | null
  product_name: string
  unit_price_cents: number
  quantity: number
  line_total_cents: number
}

export interface Order {
  id: number
  user_id: number
  user_name: string
  user_email: string
  status: OrderStatus
  total_cents: number
  item_count: number
  shipping_name: string
  shipping_address: string
  shipping_city: string
  shipping_postal_code: string
  notes: string | null
  created_at: string
  updated_at: string
  items?: OrderItem[]
}

export interface CreateOrderInput {
  items: { product_id: number; quantity: number }[]
  shipping_name: string
  shipping_address: string
  shipping_city: string
  shipping_postal_code: string
  notes: string | null
}

export interface DashboardStats {
  users_total: number
  users_new_7d: number
  products_total: number
  products_active: number
  products_low_stock: number
  orders_total: number
  orders_pending: number
  orders_paid: number
  orders_shipped: number
  orders_delivered: number
  orders_cancelled: number
  revenue_cents: number
}
