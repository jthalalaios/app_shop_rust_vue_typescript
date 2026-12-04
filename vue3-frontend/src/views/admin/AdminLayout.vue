<script setup lang="ts">
import { computed } from 'vue'

import { Permission } from '@/auth/permissions'
import { useAuthStore } from '@/stores/auth'

const auth = useAuthStore()

// Only sections this user may open (the API enforces the same rules)
const links = computed(() =>
  [
    { to: '/admin/dashboard', label: 'Dashboard', permission: Permission.DashboardView, icon: 'M3 13h8V3H3zm0 8h8v-6H3zm10 0h8V11h-8zm0-18v6h8V3z' },
    { to: '/admin/products', label: 'Products', permission: Permission.CatalogManage, icon: 'M21 16.5c0 .4-.2.7-.5.9l-7.9 4.4a1 1 0 0 1-1.1 0l-7.9-4.4a1 1 0 0 1-.6-.9v-9c0-.4.2-.7.5-.9l7.9-4.4a1 1 0 0 1 1.1 0l7.9 4.4c.3.2.5.5.5.9z' },
    { to: '/admin/categories', label: 'Categories', permission: Permission.CatalogManage, icon: 'M10 3H4a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h6a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1m10 0h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h6a1 1 0 0 0 1-1V4a1 1 0 0 0-1-1M10 13H4a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h6a1 1 0 0 0 1-1v-6a1 1 0 0 0-1-1m7 0a4 4 0 1 0 0 8 4 4 0 0 0 0-8' },
    { to: '/admin/orders', label: 'Orders', permission: Permission.OrdersViewAll, icon: 'M7 18a2 2 0 1 1 0 4 2 2 0 0 1 0-4m10 0a2 2 0 1 1 0 4 2 2 0 0 1 0-4M1 2h3.3l.9 2H21a1 1 0 0 1 .9 1.4l-3.6 6.5a2 2 0 0 1-1.8 1.1H8.1l-.9 1.6V15h12v2H7a2 2 0 0 1-1.7-3l1.3-2.4L3 4H1z' },
    { to: '/admin/users', label: 'Users', permission: Permission.UsersView, icon: 'M16 11a4 4 0 1 0-4-4 4 4 0 0 0 4 4m-8 0a3 3 0 1 0-3-3 3 3 0 0 0 3 3m0 2c-2.3 0-7 1.2-7 3.5V19h7v-2.5c0-.9.4-1.7 1-2.4-.4 0-.7-.1-1-.1m8 0c-2.7 0-8 1.3-8 4v2h16v-2c0-2.7-5.3-4-8-4' },
  ].filter((l) => auth.can(l.permission)),
)
</script>

<template>
  <div class="container page admin">
    <aside class="sidebar card" aria-label="Back office">
      <div class="side-head">
        <strong>Back office</strong>
        <span class="badge badge-primary">{{ auth.user?.role }}</span>
      </div>
      <nav>
        <RouterLink v-for="l in links" :key="l.to" :to="l.to" class="side-link">
          <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path fill="currentColor" :d="l.icon" /></svg>
          {{ l.label }}
        </RouterLink>
      </nav>
    </aside>
    <section class="admin-main">
      <RouterView />
    </section>
  </div>
</template>

<style scoped>
.admin {
  display: grid;
  grid-template-columns: 230px minmax(0, 1fr);
  gap: 28px;
  align-items: start;
}

.sidebar {
  position: sticky;
  top: 84px;
  padding: 12px;
}

.side-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 10px 14px;
  border-bottom: 1px solid var(--border);
  margin-bottom: 8px;
}

nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.side-link {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  color: var(--text);
  font-weight: 600;
}

.side-link:hover {
  background: var(--surface-2);
  text-decoration: none;
}

.side-link.router-link-active {
  background: var(--primary-soft);
  color: var(--primary);
}

@media (max-width: 900px) {
  .admin {
    grid-template-columns: 1fr;
  }

  .sidebar {
    position: static;
  }

  nav {
    flex-direction: row;
    overflow-x: auto;
  }
}
</style>
