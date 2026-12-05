// Session state: the bearer token, the signed-in user and their permissions.
//
// Token storage: sessionStorage by default (gone when the tab closes); localStorage only when
// the user ticks "Remember me". The token is opaque and revocable server side; the production
// CSP (script-src 'self') is what keeps injected scripts from reading it.

import { defineStore } from 'pinia'
import { computed, ref } from 'vue'

import { authApi } from '@/api'
import { ApiError, configureHttp } from '@/api/http'
import type { Me, RegisterResponse, TokenResponse, User } from '@/api/types'
import type { Permission } from '@/auth/permissions'

const STORAGE_KEY = 'shop.auth.token'

function readStoredToken(): string | null {
  try {
    return sessionStorage.getItem(STORAGE_KEY) ?? localStorage.getItem(STORAGE_KEY)
  } catch {
    return null // storage disabled (privacy mode)
  }
}

function writeStoredToken(token: string | null, remember: boolean): void {
  try {
    sessionStorage.removeItem(STORAGE_KEY)
    localStorage.removeItem(STORAGE_KEY)
    if (token) (remember ? localStorage : sessionStorage).setItem(STORAGE_KEY, token)
  } catch {
    /* the session then lives in memory only */
  }
}

export const useAuthStore = defineStore('auth', () => {
  const token = ref<string | null>(readStoredToken())
  const user = ref<Me | null>(null)
  const ready = ref(false)
  let initPromise: Promise<void> | null = null
  let expiryTimer: ReturnType<typeof setTimeout> | undefined
  let sessionEndedHandler: (reason: 'expired' | 'revoked') => void = () => {}
  let signedInHandler: (user: User) => void = () => {}

  const isAuthenticated = computed(() => token.value !== null && user.value !== null)
  const permissions = computed(() => new Set<Permission>(user.value?.permissions ?? []))

  function can(permission: Permission): boolean {
    return permissions.value.has(permission)
  }

  function canAny(list: Permission[]): boolean {
    return list.some(can)
  }

  function scheduleExpiry(expiresAt: string): void {
    clearTimeout(expiryTimer)
    const ms = new Date(expiresAt).getTime() - Date.now()
    // setTimeout overflows above ~24.8 days; the API rejects the token anyway when it expires
    if (ms > 0 && ms < 2_000_000_000) {
      expiryTimer = setTimeout(() => endSession('expired'), ms)
    }
  }

  function clear(): void {
    clearTimeout(expiryTimer)
    token.value = null
    user.value = null
    writeStoredToken(null, false)
  }

  /** Server said 401 (revoked, expired, account disabled) or the expiry timer fired */
  function endSession(reason: 'expired' | 'revoked'): void {
    if (!token.value) return
    clear()
    sessionEndedHandler(reason)
  }

  function onSessionEnded(handler: (reason: 'expired' | 'revoked') => void): void {
    sessionEndedHandler = handler
  }

  /** Called with the full account after every sign-in (applies its language and currency) */
  function onSignedIn(handler: (user: User) => void): void {
    signedInHandler = handler
  }

  function startSession(response: TokenResponse, remember: boolean): void {
    token.value = response.token
    writeStoredToken(response.token, remember)
    const { id, name, email, role, permissions } = response.user
    user.value = { id, name, email, role, permissions, token_expires_at: response.expires_at }
    scheduleExpiry(response.expires_at)
    signedInHandler(response.user)
  }

  async function refreshUser(): Promise<void> {
    const me = await authApi.me()
    user.value = me
    scheduleExpiry(me.token_expires_at)
  }

  /** Restores the session from storage once per page load (router guard awaits it) */
  function init(): Promise<void> {
    initPromise ??= (async () => {
      if (token.value) {
        try {
          await refreshUser()
        } catch (err) {
          // 401 already cleared the session; anything else (offline) keeps the token for a retry
          if (!(err instanceof ApiError && err.status === 401)) user.value = null
        }
      }
      ready.value = true
    })()
    return initPromise
  }

  async function login(email: string, password: string, remember: boolean): Promise<void> {
    startSession(await authApi.login(email, password), remember)
  }

  /** Creates the account; no session until the emailed link has been followed */
  function register(name: string, email: string, password: string, currency?: string): Promise<RegisterResponse> {
    return authApi.register(name, email, password, currency)
  }

  /** Completes a Google sign-in: the one-time code from the callback becomes a session */
  async function loginWithGoogle(code: string): Promise<void> {
    startSession(await authApi.googleExchange(code), false)
  }

  async function logout(): Promise<void> {
    try {
      if (token.value) await authApi.logout()
    } catch {
      /* the token is dropped locally either way */
    } finally {
      clear()
    }
  }

  async function logoutEverywhere(): Promise<void> {
    try {
      await authApi.logoutAll()
    } finally {
      clear()
    }
  }

  // Every request carries the token; a 401 on an authenticated request ends the session
  configureHttp(
    () => token.value,
    () => endSession('revoked'),
  )

  // Another tab signed in or out ("Remember me" sessions share localStorage)
  window.addEventListener('storage', (event) => {
    if (event.key !== STORAGE_KEY) return
    if (!event.newValue) {
      clear()
      sessionEndedHandler('revoked')
    } else if (event.newValue !== token.value) {
      token.value = event.newValue
      refreshUser().catch(() => clear())
    }
  })

  return {
    token,
    user,
    ready,
    isAuthenticated,
    can,
    canAny,
    init,
    login,
    register,
    loginWithGoogle,
    logout,
    logoutEverywhere,
    refreshUser,
    onSessionEnded,
    onSignedIn,
  }
})
