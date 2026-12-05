<script setup lang="ts">
import { ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'

import { BACK_OFFICE, Permission } from '@/auth/permissions'
import PreferenceSelectors from '@/components/PreferenceSelectors.vue'
import { t } from '@/i18n'
import { roleLabel } from '@/i18n/labels'
import { useAuthStore } from '@/stores/auth'
import { useCartStore } from '@/stores/cart'
import { usePreferencesStore } from '@/stores/preferences'
import { useRealtimeStore } from '@/stores/realtime'
import { useSupportStore } from '@/stores/support'
import { useToastStore } from '@/stores/toast'

const auth = useAuthStore()
const cart = useCartStore()
const toast = useToastStore()
const support = useSupportStore()
const route = useRoute()
const router = useRouter()
const preferences = usePreferencesStore()
const realtime = useRealtimeStore()

const search = ref('')
const menuOpen = ref(false)
const userMenuOpen = ref(false)

// Close menus on navigation
watch(
  () => route.fullPath,
  () => {
    menuOpen.value = false
    userMenuOpen.value = false
  },
)

function submitSearch(): void {
  const term = search.value.trim()
  void router.push({ name: 'catalog', query: term ? { search: term } : {} })
}

async function signOut(): Promise<void> {
  await auth.logout()
  toast.success(t('auth.signed_out'))
  void router.push({ name: 'home' })
}
</script>

<template>
  <header class="header">
    <div class="container header-inner">
      <RouterLink to="/" class="brand" :aria-label="$t('titles.home')">
        <img src="/favicon.svg" alt="" width="32" height="32" />
        <span>{{ $t('app.name') }}</span>
      </RouterLink>

      <form class="search" role="search" @submit.prevent="submitSearch">
        <label class="sr-only" for="header-search">{{ $t('nav.search_label') }}</label>
        <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" d="M10 2a8 8 0 0 1 6.32 12.9l5.39 5.4-1.41 1.4-5.4-5.38A8 8 0 1 1 10 2m0 2a6 6 0 1 0 0 12 6 6 0 0 0 0-12" /></svg>
        <input id="header-search" v-model="search" class="input" type="search" :placeholder="$t('nav.search_placeholder')" maxlength="100" />
      </form>

      <nav class="nav" :class="{ open: menuOpen }" :aria-label="$t('nav.main')">
        <RouterLink to="/products" class="nav-link">{{ $t('nav.products') }}</RouterLink>
        <RouterLink v-if="auth.isAuthenticated && auth.can(Permission.ChatPost)" to="/chat" class="nav-link">
          {{ $t('nav.chat') }}
          <span
            class="live-dot"
            :class="realtime.status"
            :title="realtime.status === 'open' ? $t('chat.live') : realtime.status === 'idle' ? '' : $t('chat.connecting')"
            aria-hidden="true"
          ></span>
        </RouterLink>
        <RouterLink v-if="auth.isAuthenticated && auth.can(Permission.SupportCreate) && !auth.can(Permission.SupportManage)" to="/support" class="nav-link">
          {{ $t('nav.support') }}
        </RouterLink>
        <RouterLink v-if="auth.isAuthenticated && auth.canAny(BACK_OFFICE)" to="/admin" class="nav-link">
          <span class="badge badge-primary">{{ auth.user ? roleLabel(auth.user.role) : '' }}</span> {{ $t('nav.back_office') }}
          <span
            v-if="auth.can(Permission.SupportManage) && support.waitingCount"
            class="waiting-count"
            :title="$t('nav.support_waiting', { count: support.waitingCount })"
          >
            {{ support.waitingCount }}
            <span class="sr-only">{{ $t('nav.support_waiting', { count: support.waitingCount }) }}</span>
          </span>
        </RouterLink>
        <PreferenceSelectors class="show-sm" />
      </nav>

      <div class="actions">
        <PreferenceSelectors class="hide-sm" />
        <button class="icon-btn" type="button" :aria-label="preferences.isDark ? $t('nav.theme_light') : $t('nav.theme_dark')" @click="preferences.toggleTheme()">
          <svg v-if="preferences.isDark" viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path fill="currentColor" d="M12 7a5 5 0 1 1 0 10 5 5 0 0 1 0-10m0-5 2 3h-4zm0 20-2-3h4zM2 12l3-2v4zm20 0-3 2v-4zM4.9 4.9l3.5.7-2.8 2.8zm14.2 14.2-3.5-.7 2.8-2.8zM4.9 19.1l.7-3.5 2.8 2.8zM19.1 4.9l-.7 3.5-2.8-2.8z" /></svg>
          <svg v-else viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path fill="currentColor" d="M12.1 22c-5.6 0-10.1-4.5-10.1-10.1 0-4.6 3-8.5 7.3-9.7a.8.8 0 0 1 1 1A8 8 0 0 0 20.8 13.7a.8.8 0 0 1 1 1c-1.2 4.3-5.1 7.3-9.7 7.3" /></svg>
        </button>

        <RouterLink to="/cart" class="icon-btn" :aria-label="$t('nav.cart', { count: cart.count })">
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path fill="currentColor" d="M7 18a2 2 0 1 1 0 4 2 2 0 0 1 0-4m10 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4M1 2h3.3l.9 2H21a1 1 0 0 1 .9 1.4l-3.6 6.5a2 2 0 0 1-1.8 1.1H8.1l-.9 1.6V15h12v2H7a2 2 0 0 1-1.7-3l1.3-2.4L3 4H1z" /></svg>
          <span v-if="cart.count" class="cart-count">{{ cart.count > 99 ? '99+' : cart.count }}</span>
        </RouterLink>

        <template v-if="auth.isAuthenticated">
          <div class="user-menu">
            <button class="avatar" type="button" :aria-expanded="userMenuOpen" aria-haspopup="menu" @click="userMenuOpen = !userMenuOpen">
              {{ auth.user?.name.charAt(0).toUpperCase() }}
            </button>
            <div v-if="userMenuOpen" class="dropdown card" role="menu">
              <div class="dropdown-head">
                <strong>{{ auth.user?.name }}</strong>
                <span class="muted">{{ auth.user?.email }}</span>
              </div>
              <RouterLink to="/account" role="menuitem">{{ $t('nav.my_account') }}</RouterLink>
              <RouterLink to="/orders" role="menuitem">{{ $t('nav.my_orders') }}</RouterLink>
              <RouterLink v-if="auth.can(Permission.SupportCreate)" to="/support" role="menuitem">{{ $t('nav.support') }}</RouterLink>
              <button type="button" role="menuitem" @click="signOut">{{ $t('nav.sign_out') }}</button>
            </div>
          </div>
        </template>
        <template v-else>
          <RouterLink to="/login" class="btn btn-ghost btn-sm">{{ $t('nav.sign_in') }}</RouterLink>
          <RouterLink to="/register" class="btn btn-primary btn-sm hide-sm">{{ $t('nav.create_account') }}</RouterLink>
        </template>

        <button class="icon-btn menu-toggle" type="button" :aria-label="$t('nav.menu')" :aria-expanded="menuOpen" @click="menuOpen = !menuOpen">
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path fill="currentColor" d="M3 6h18v2H3zm0 5h18v2H3zm0 5h18v2H3z" /></svg>
        </button>
      </div>
    </div>
  </header>
</template>

<style scoped>
.header {
  position: sticky;
  top: 0;
  z-index: 40;
  background: color-mix(in srgb, var(--surface) 88%, transparent);
  backdrop-filter: saturate(180%) blur(12px);
  border-bottom: 1px solid var(--border);
}

.header-inner {
  display: flex;
  align-items: center;
  gap: 18px;
  height: 64px;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  font-weight: 800;
  font-size: 1.2rem;
  color: var(--text);
}

.brand:hover {
  text-decoration: none;
}

.search {
  flex: 1;
  max-width: 460px;
  position: relative;
  display: flex;
  align-items: center;
}

.search svg {
  position: absolute;
  left: 12px;
  color: var(--text-muted);
}

.search .input {
  padding-left: 38px;
  border-radius: 999px;
  background: var(--surface-2);
  border-color: transparent;
}

.nav {
  display: flex;
  gap: 6px;
}

.nav-link {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  border-radius: var(--radius-sm);
  color: var(--text);
  font-weight: 600;
}

.nav-link:hover,
.nav-link.router-link-active {
  background: var(--surface-2);
  text-decoration: none;
}

.actions {
  display: flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
}

.cart-count {
  position: absolute;
  top: 2px;
  right: 0;
  min-width: 18px;
  height: 18px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--accent);
  color: #fff;
  font-size: 0.7rem;
  font-weight: 800;
  display: grid;
  place-items: center;
}

.user-menu {
  position: relative;
}

.avatar {
  width: 38px;
  height: 38px;
  border-radius: 50%;
  border: 0;
  cursor: pointer;
  color: #fff;
  font-weight: 800;
  background: linear-gradient(135deg, var(--primary), var(--accent));
}

.dropdown {
  position: absolute;
  right: 0;
  top: calc(100% + 8px);
  min-width: 220px;
  padding: 6px;
  display: flex;
  flex-direction: column;
  box-shadow: var(--shadow-lg);
}

.dropdown-head {
  display: flex;
  flex-direction: column;
  padding: 8px 10px 10px;
  border-bottom: 1px solid var(--border);
  margin-bottom: 4px;
  font-size: 0.9rem;
  overflow: hidden;
  text-overflow: ellipsis;
}

.dropdown a,
.dropdown button {
  text-align: left;
  padding: 9px 10px;
  border-radius: var(--radius-sm);
  color: var(--text);
  background: none;
  border: 0;
  font: inherit;
  cursor: pointer;
}

.dropdown a:hover,
.dropdown button:hover {
  background: var(--surface-2);
  text-decoration: none;
}

.menu-toggle {
  display: none;
}

.show-sm {
  display: none;
}

.live-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--text-muted);
}

.live-dot.open {
  background: var(--success);
}

.live-dot.connecting,
.live-dot.reconnecting {
  background: var(--warning, #d97706);
}

.waiting-count {
  min-width: 20px;
  height: 20px;
  padding: 0 6px;
  border-radius: 999px;
  background: var(--danger);
  color: #fff;
  font-size: 0.72rem;
  font-weight: 800;
  display: inline-grid;
  place-items: center;
}

@media (max-width: 900px) {
  .search {
    display: none;
  }

  .menu-toggle {
    display: inline-grid;
  }

  .nav {
    display: none;
    position: absolute;
    top: 64px;
    left: 0;
    right: 0;
    flex-direction: column;
    padding: 12px 16px;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
    box-shadow: var(--shadow);
  }

  .nav.open {
    display: flex;
  }

  .hide-sm {
    display: none;
  }

  .show-sm {
    display: flex;
    padding: 8px 12px;
  }
}
</style>
