// Routes and their access rules. Guards mirror the API's permissions so users never land on a
// page that would only answer 403; the API still enforces every rule on its own.

import { createRouter, createWebHistory, type RouteLocationNormalized } from 'vue-router'

import { BACK_OFFICE, Permission } from '@/auth/permissions'
import { type MessageKey, t } from '@/i18n'
import { useAuthStore } from '@/stores/auth'

declare module 'vue-router' {
  interface RouteMeta {
    /** i18n key of the page title (document.title) */
    title?: MessageKey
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
    { path: '/', name: 'home', component: () => import('@/views/HomeView.vue'), meta: { title: 'titles.home' } },
    { path: '/products', name: 'catalog', component: () => import('@/views/CatalogView.vue'), meta: { title: 'titles.products' } },
    {
      path: '/products/:id(\\d+)/:slug?',
      name: 'product',
      component: () => import('@/views/ProductView.vue'),
      props: (route) => ({ id: Number(route.params.id) }),
      meta: { title: 'titles.product' },
    },
    { path: '/cart', name: 'cart', component: () => import('@/views/CartView.vue'), meta: { title: 'titles.cart' } },
    {
      path: '/checkout',
      name: 'checkout',
      component: () => import('@/views/CheckoutView.vue'),
      meta: { title: 'titles.checkout', permission: Permission.OrdersCreate },
    },
    {
      path: '/orders',
      name: 'orders',
      component: () => import('@/views/OrdersView.vue'),
      meta: { title: 'titles.orders', permission: Permission.OrdersViewOwn },
    },
    {
      path: '/orders/:id(\\d+)',
      name: 'order',
      component: () => import('@/views/OrderView.vue'),
      props: (route) => ({ id: Number(route.params.id) }),
      meta: { title: 'titles.order', requiresAuth: true },
    },
    { path: '/account', name: 'account', component: () => import('@/views/AccountView.vue'), meta: { title: 'titles.account', requiresAuth: true } },
    {
      path: '/chat',
      name: 'chat',
      component: () => import('@/views/ChatView.vue'),
      meta: { title: 'titles.chat', permission: Permission.ChatPost },
    },
    {
      path: '/support',
      name: 'support',
      component: () => import('@/views/SupportView.vue'),
      meta: { title: 'titles.support', permission: Permission.SupportCreate },
    },
    // Google sign-in lands here (no guard: the one-time code in the hash is exchanged on load)
    { path: '/auth/callback', name: 'auth-callback', component: () => import('@/views/AuthCallbackView.vue'), meta: { title: 'titles.auth_callback' } },
    { path: '/login', name: 'login', component: () => import('@/views/LoginView.vue'), meta: { title: 'titles.login', guestOnly: true } },
    { path: '/register', name: 'register', component: () => import('@/views/RegisterView.vue'), meta: { title: 'titles.register', guestOnly: true } },
    // Target of the emailed verification link (works signed in or out)
    { path: '/verify-email', name: 'verify-email', component: () => import('@/views/VerifyEmailView.vue'), meta: { title: 'titles.verify_email' } },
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
          meta: { title: 'titles.dashboard', permission: Permission.DashboardView },
        },
        {
          path: 'products',
          name: 'admin-products',
          component: () => import('@/views/admin/ProductsView.vue'),
          meta: { title: 'titles.admin_products', permission: Permission.CatalogManage },
        },
        {
          path: 'categories',
          name: 'admin-categories',
          component: () => import('@/views/admin/CategoriesView.vue'),
          meta: { title: 'titles.categories', permission: Permission.CatalogManage },
        },
        {
          path: 'orders',
          name: 'admin-orders',
          component: () => import('@/views/admin/OrdersView.vue'),
          meta: { title: 'titles.admin_orders', permission: Permission.OrdersViewAll },
        },
        {
          path: 'users',
          name: 'admin-users',
          component: () => import('@/views/admin/UsersView.vue'),
          meta: { title: 'titles.users', permission: Permission.UsersView },
        },
        {
          path: 'support',
          name: 'admin-support',
          component: () => import('@/views/admin/SupportDeskView.vue'),
          meta: { title: 'titles.admin_support', permission: Permission.SupportManage },
        },
        {
          path: 'moderation',
          name: 'admin-moderation',
          component: () => import('@/views/admin/ModerationView.vue'),
          meta: { title: 'titles.moderation', permission: Permission.ChatModerate },
        },
        {
          path: 'currencies',
          name: 'admin-currencies',
          component: () => import('@/views/admin/CurrenciesView.vue'),
          meta: { title: 'titles.currencies', permission: Permission.CurrenciesManage },
        },
      ],
    },
    { path: '/forbidden', name: 'forbidden', component: () => import('@/views/ForbiddenView.vue'), meta: { title: 'titles.forbidden' } },
    { path: '/:pathMatch(.*)*', name: 'not-found', component: () => import('@/views/NotFoundView.vue'), meta: { title: 'titles.not_found' } },
  ],
})

function firstAdminPage(): string {
  const auth = useAuthStore()
  if (auth.can(Permission.DashboardView)) return 'admin-dashboard'
  if (auth.can(Permission.CatalogManage)) return 'admin-products'
  if (auth.can(Permission.OrdersViewAll)) return 'admin-orders'
  if (auth.can(Permission.UsersView)) return 'admin-users'
  if (auth.can(Permission.SupportManage)) return 'admin-support'
  if (auth.can(Permission.ChatModerate)) return 'admin-moderation'
  return 'admin-currencies'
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

/** Translated document title (also re-applied when the language changes) */
export function applyTitle(to: RouteLocationNormalized): void {
  const app = t('app.name')
  document.title = to.meta.title ? `${t(to.meta.title)} · ${app}` : app
}

router.afterEach(applyTitle)

export default router
