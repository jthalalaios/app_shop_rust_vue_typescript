// Routes and their access rules. Guards mirror the API's permissions so users never land on a
// page that would only answer 403; the API still enforces every rule on its own.

import { createRouter, createWebHistory, type RouteLocationNormalized } from 'vue-router'

import { BACK_OFFICE, Permission } from '@/auth/permissions'
import { useAuthStore } from '@/stores/auth'

declare module 'vue-router' {
  interface RouteMeta {
    title?: string
    /** Signed-in users only */
    requiresAuth?: boolean
    /** Signed-out users only (login, register) */
    guestOnly?: boolean
    /** Requires this permission (implies requiresAuth) */
    permission?: Permission
    /** Requires any of these permissions (implies requiresAuth) */
    anyPermission?: Permission[]
  }
}

const router = createRouter({
  history: createWebHistory(),
  scrollBehavior: (to, from, saved) => saved ?? (to.path !== from.path ? { top: 0 } : undefined),
  routes: [
    { path: '/', name: 'home', component: () => import('@/views/HomeView.vue'), meta: { title: 'Home' } },
    { path: '/products', name: 'catalog', component: () => import('@/views/CatalogView.vue'), meta: { title: 'Products' } },
    {
      path: '/products/:id(\\d+)/:slug?',
      name: 'product',
      component: () => import('@/views/ProductView.vue'),
      props: (route) => ({ id: Number(route.params.id) }),
      meta: { title: 'Product' },
    },
    { path: '/cart', name: 'cart', component: () => import('@/views/CartView.vue'), meta: { title: 'Cart' } },
    {
      path: '/checkout',
      name: 'checkout',
      component: () => import('@/views/CheckoutView.vue'),
      meta: { title: 'Checkout', permission: Permission.OrdersCreate },
    },
    {
      path: '/orders',
      name: 'orders',
      component: () => import('@/views/OrdersView.vue'),
      meta: { title: 'My orders', permission: Permission.OrdersViewOwn },
    },
    {
      path: '/orders/:id(\\d+)',
      name: 'order',
      component: () => import('@/views/OrderView.vue'),
      props: (route) => ({ id: Number(route.params.id) }),
      meta: { title: 'Order', requiresAuth: true },
    },
    { path: '/account', name: 'account', component: () => import('@/views/AccountView.vue'), meta: { title: 'My account', requiresAuth: true } },
    { path: '/login', name: 'login', component: () => import('@/views/LoginView.vue'), meta: { title: 'Sign in', guestOnly: true } },
    { path: '/register', name: 'register', component: () => import('@/views/RegisterView.vue'), meta: { title: 'Create account', guestOnly: true } },
    {
      path: '/admin',
      component: () => import('@/views/admin/AdminLayout.vue'),
      meta: { anyPermission: BACK_OFFICE },
      children: [
        // Resolved in the guard below, once the session is restored (a `redirect` function
        // would run before that and see no permissions on a fresh page load)
        { path: '', name: 'admin', component: { render: () => null } },
        {
          path: 'dashboard',
          name: 'admin-dashboard',
          component: () => import('@/views/admin/DashboardView.vue'),
          meta: { title: 'Dashboard', permission: Permission.DashboardView },
        },
        {
          path: 'products',
          name: 'admin-products',
          component: () => import('@/views/admin/ProductsView.vue'),
          meta: { title: 'Products', permission: Permission.CatalogManage },
        },
        {
          path: 'categories',
          name: 'admin-categories',
          component: () => import('@/views/admin/CategoriesView.vue'),
          meta: { title: 'Categories', permission: Permission.CatalogManage },
        },
        {
          path: 'orders',
          name: 'admin-orders',
          component: () => import('@/views/admin/OrdersView.vue'),
          meta: { title: 'Orders', permission: Permission.OrdersViewAll },
        },
        {
          path: 'users',
          name: 'admin-users',
          component: () => import('@/views/admin/UsersView.vue'),
          meta: { title: 'Users', permission: Permission.UsersView },
        },
      ],
    },
    { path: '/forbidden', name: 'forbidden', component: () => import('@/views/ForbiddenView.vue'), meta: { title: 'Access denied' } },
    { path: '/:pathMatch(.*)*', name: 'not-found', component: () => import('@/views/NotFoundView.vue'), meta: { title: 'Not found' } },
  ],
})

function firstAdminPage(): string {
  const auth = useAuthStore()
  if (auth.can(Permission.DashboardView)) return 'admin-dashboard'
  if (auth.can(Permission.CatalogManage)) return 'admin-products'
  if (auth.can(Permission.OrdersViewAll)) return 'admin-orders'
  return 'admin-users'
}

/** Only same-app paths: never redirect to another origin after login (open redirect) */
export function safeRedirect(value: unknown): string {
  return typeof value === 'string' && value.startsWith('/') && !value.startsWith('//') && !value.startsWith('/\\') ? value : '/'
}

function accessDenied(to: RouteLocationNormalized): boolean {
  const auth = useAuthStore()
  return to.matched.some(({ meta }) => {
    if (meta.permission && !auth.can(meta.permission)) return true
    if (meta.anyPermission && !auth.canAny(meta.anyPermission)) return true
    return false
  })
}

router.beforeEach(async (to) => {
  const auth = useAuthStore()
  await auth.init()

  const needsAuth = to.matched.some(({ meta }) => meta.requiresAuth || meta.permission || meta.anyPermission)
  if (needsAuth && !auth.isAuthenticated) {
    return { name: 'login', query: { redirect: to.fullPath } }
  }
  if (to.meta.guestOnly && auth.isAuthenticated) {
    return safeRedirect(to.query.redirect)
  }
  if (needsAuth && accessDenied(to)) {
    return { name: 'forbidden' }
  }
  if (to.name === 'admin') {
    return { name: firstAdminPage(), replace: true }
  }
  return true
})

router.afterEach((to) => {
  document.title = to.meta.title ? `${to.meta.title} · Shop` : 'Shop'
})

export default router
