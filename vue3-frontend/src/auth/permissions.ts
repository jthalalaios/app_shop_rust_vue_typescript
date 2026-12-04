import type { MessageKey } from '@/i18n'

// Permission names issued by the API (rust-api/src/policies). The API decides who holds which
// permission and enforces every one of them; the SPA only uses them to shape the UI.

export const Permission = {
  OrdersCreate: 'orders.create',
  OrdersViewOwn: 'orders.view_own',
  OrdersViewAll: 'orders.view_all',
  OrdersUpdateStatus: 'orders.update_status',
  CatalogManage: 'catalog.manage',
  DashboardView: 'dashboard.view',
  UsersView: 'users.view',
  UsersManage: 'users.manage',
  ChatPost: 'chat.post',
  ChatModerate: 'chat.moderate',
  SupportCreate: 'support.create',
  SupportManage: 'support.manage',
  CurrenciesManage: 'currencies.manage',
} as const

export type Permission = (typeof Permission)[keyof typeof Permission]

/** Any back-office permission: shows the "Admin" entry point */
export const BACK_OFFICE: Permission[] = [
  Permission.DashboardView,
  Permission.CatalogManage,
  Permission.OrdersViewAll,
  Permission.UsersView,
  Permission.SupportManage,
  Permission.ChatModerate,
  Permission.CurrenciesManage,
]

/** i18n key of a permission's label: 'orders.view_own' -> 'permissions.orders_view_own' */
export function permissionKey(permission: Permission): MessageKey {
  return `permissions.${permission.replace('.', '_')}` as MessageKey
}
