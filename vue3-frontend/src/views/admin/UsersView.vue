<script setup lang="ts">
import { onMounted, reactive, ref, watch } from 'vue'

import { adminApi } from '@/api'
import { ROLES, type Paginated, type Role, type User } from '@/api/types'
import { Permission } from '@/auth/permissions'
import EmptyState from '@/components/EmptyState.vue'
import PaginationBar from '@/components/PaginationBar.vue'
import { useDebounced } from '@/composables/useDebounced'
import { useLatest } from '@/composables/useLatest'
import { useAuthStore } from '@/stores/auth'
import { useToastStore } from '@/stores/toast'
import { formatDate, formatDateTime } from '@/utils/format'

const auth = useAuthStore()
const toast = useToastStore()
const latest = useLatest()

const result = ref<Paginated<User> | null>(null)
const loading = ref(false)
const busy = ref<number | null>(null)
const filters = reactive<{ search: string; role: Role | ''; active: '' | 'true' | 'false'; page: number }>({
  search: '',
  role: '',
  active: '',
  page: 1,
})
const search = ref('')
const debouncedSearch = useDebounced(search, 400)
watch(debouncedSearch, (v) => {
  filters.search = v.trim()
  filters.page = 1
})

async function load(): Promise<void> {
  loading.value = true
  try {
    const page = await latest((signal) =>
      adminApi.users(
        {
          page: filters.page,
          search: filters.search || undefined,
          role: filters.role || undefined,
          is_active: filters.active === '' ? undefined : filters.active === 'true',
        },
        signal,
      ),
    )
    if (page) result.value = page
  } catch (err) {
    toast.error(err, 'Could not load users.')
  } finally {
    loading.value = false
  }
}

watch(filters, load, { deep: true })
onMounted(load)

const canManage = () => auth.can(Permission.UsersManage)
const isSelf = (u: User) => u.id === auth.user?.id

async function update(user: User, changes: { role?: Role; is_active?: boolean }): Promise<void> {
  if (changes.is_active === false && !window.confirm(`Disable ${user.email}? They are signed out immediately.`)) return
  if (changes.role && !window.confirm(`Change ${user.email} to ${changes.role}?`)) {
    await load() // reset the select
    return
  }
  busy.value = user.id
  try {
    Object.assign(user, await adminApi.updateUser(user.id, changes))
    toast.success('User updated. The change applies immediately.')
  } catch (err) {
    toast.error(err)
    await load()
  } finally {
    busy.value = null
  }
}
</script>

<template>
  <div>
    <div class="page-head">
      <div>
        <h1>Users</h1>
        <p class="muted">{{ result?.meta.total.toLocaleString() ?? '…' }} accounts</p>
      </div>
    </div>

    <div class="toolbar">
      <input v-model="search" class="input" type="search" placeholder="Search name or email…" aria-label="Search users" maxlength="100" />
      <select v-model="filters.role" class="select" aria-label="Role" @change="filters.page = 1">
        <option value="">All roles</option>
        <option v-for="r in ROLES" :key="r" :value="r">{{ r }}</option>
      </select>
      <select v-model="filters.active" class="select" aria-label="Status" @change="filters.page = 1">
        <option value="">Any status</option>
        <option value="true">Active</option>
        <option value="false">Disabled</option>
      </select>
    </div>

    <EmptyState v-if="result && result.data.length === 0" title="No users found" />
    <div v-else class="table-wrap" :class="{ dimmed: loading }">
      <table class="table">
        <thead>
          <tr>
            <th>User</th>
            <th>Role</th>
            <th>Status</th>
            <th>Last sign-in</th>
            <th>Joined</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="!result"><td colspan="5"><div class="skeleton" style="height: 200px" /></td></tr>
          <tr v-for="u in result?.data" :key="u.id">
            <td>
              <strong>{{ u.name }}</strong> <span v-if="isSelf(u)" class="badge badge-primary">you</span>
              <div class="muted small">{{ u.email }}</div>
            </td>
            <td>
              <select
                v-if="canManage() && !isSelf(u)"
                class="select role"
                :value="u.role"
                :disabled="busy === u.id"
                :aria-label="`Role of ${u.email}`"
                @change="update(u, { role: ($event.target as HTMLSelectElement).value as Role })"
              >
                <option v-for="r in ROLES" :key="r" :value="r">{{ r }}</option>
              </select>
              <span v-else class="badge badge-primary">{{ u.role }}</span>
            </td>
            <td>
              <button
                v-if="canManage() && !isSelf(u)"
                class="btn btn-sm"
                :class="u.is_active ? 'btn-danger' : ''"
                type="button"
                :disabled="busy === u.id"
                @click="update(u, { is_active: !u.is_active })"
              >
                {{ u.is_active ? 'Disable' : 'Enable' }}
              </button>
              <span v-else class="badge" :class="u.is_active ? 'badge-success' : 'badge-danger'">{{ u.is_active ? 'Active' : 'Disabled' }}</span>
              <span v-if="canManage() && !isSelf(u) && !u.is_active" class="badge badge-danger status-note">Disabled</span>
            </td>
            <td class="small">{{ u.last_login_at ? formatDateTime(u.last_login_at) : '—' }}</td>
            <td class="small">{{ formatDate(u.created_at) }}</td>
          </tr>
        </tbody>
      </table>
    </div>
    <PaginationBar v-if="result" :meta="result.meta" @change="(p) => (filters.page = p)" />
  </div>
</template>

<style scoped>
.toolbar {
  display: grid;
  grid-template-columns: minmax(0, 2fr) minmax(0, 1fr) minmax(0, 1fr);
  gap: 12px;
  margin-bottom: 16px;
}

.role {
  width: auto;
  min-height: 34px;
  padding: 4px 8px;
  text-transform: capitalize;
}

.small {
  font-size: 0.82rem;
}

.status-note {
  margin-left: 8px;
}

.dimmed {
  opacity: 0.6;
}

select {
  text-transform: capitalize;
}

@media (max-width: 700px) {
  .toolbar {
    grid-template-columns: 1fr;
  }
}
</style>
