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
import { t } from '@/i18n'
import { roleLabel } from '@/i18n/labels'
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
    toast.error(err, t('admin.users.load_failed'))
  } finally {
    loading.value = false
  }
}

watch(filters, load, { deep: true })
onMounted(load)

const canManage = () => auth.can(Permission.UsersManage)
const isSelf = (u: User) => u.id === auth.user?.id

async function update(user: User, changes: { role?: Role; is_active?: boolean }): Promise<void> {
  if (changes.is_active === false && !window.confirm(t('admin.users.disable_confirm', { email: user.email }))) return
  if (changes.role && !window.confirm(t('admin.users.role_confirm', { email: user.email, role: roleLabel(changes.role) }))) {
    await load() // reset the select
    return
  }
  busy.value = user.id
  try {
    Object.assign(user, await adminApi.updateUser(user.id, changes))
    toast.success(t('admin.users.updated'))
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
        <h1>{{ $t('titles.users') }}</h1>
        <p class="muted">{{ result ? $tn('admin.users.count', result.meta.total) : '…' }}</p>
      </div>
    </div>

    <div class="toolbar">
      <input v-model="search" class="input" type="search" :placeholder="$t('admin.users.search')" :aria-label="$t('admin.users.search_label')" maxlength="100" />
      <select v-model="filters.role" class="select" :aria-label="$t('admin.users.role')" @change="filters.page = 1">
        <option value="">{{ $t('admin.users.all_roles') }}</option>
        <option v-for="r in ROLES" :key="r" :value="r">{{ roleLabel(r) }}</option>
      </select>
      <select v-model="filters.active" class="select" :aria-label="$t('common.status')" @change="filters.page = 1">
        <option value="">{{ $t('admin.users.any_status') }}</option>
        <option value="true">{{ $t('common.active') }}</option>
        <option value="false">{{ $t('common.disabled') }}</option>
      </select>
    </div>

    <EmptyState v-if="result && result.data.length === 0" :title="$t('admin.users.none')" />
    <div v-else class="table-wrap" :class="{ dimmed: loading }">
      <table class="table">
        <thead>
          <tr>
            <th>{{ $t('admin.users.user') }}</th>
            <th>{{ $t('admin.users.role') }}</th>
            <th>{{ $t('common.status') }}</th>
            <th>{{ $t('admin.users.last_sign_in') }}</th>
            <th>{{ $t('admin.users.joined') }}</th>
          </tr>
        </thead>
        <tbody>
          <tr v-if="!result"><td colspan="5"><div class="skeleton" style="height: 200px" /></td></tr>
          <tr v-for="u in result?.data" :key="u.id">
            <td>
              <strong>{{ u.name }}</strong> <span v-if="isSelf(u)" class="badge badge-primary">{{ $t('common.you') }}</span>
              <div class="muted small">
                {{ u.email }}
                <span v-if="!u.email_verified_at" class="badge badge-warning">{{ $t('admin.users.unverified') }}</span>
              </div>
            </td>
            <td>
              <select
                v-if="canManage() && !isSelf(u)"
                class="select role"
                :value="u.role"
                :disabled="busy === u.id"
                :aria-label="$t('admin.users.role_of', { email: u.email })"
                @change="update(u, { role: ($event.target as HTMLSelectElement).value as Role })"
              >
                <option v-for="r in ROLES" :key="r" :value="r">{{ roleLabel(r) }}</option>
              </select>
              <span v-else class="badge badge-primary">{{ roleLabel(u.role) }}</span>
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
                {{ u.is_active ? $t('common.disable') : $t('common.enable') }}
              </button>
              <span v-else class="badge" :class="u.is_active ? 'badge-success' : 'badge-danger'">{{ u.is_active ? $t('common.active') : $t('common.disabled') }}</span>
              <span v-if="canManage() && !isSelf(u) && !u.is_active" class="badge badge-danger status-note">{{ $t('common.disabled') }}</span>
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
