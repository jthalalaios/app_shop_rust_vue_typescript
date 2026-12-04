import { ref, watchEffect } from 'vue'

export type ThemeMode = 'light' | 'dark' | 'system'
const STORAGE_KEY = 'shop.theme'

function stored(): ThemeMode {
  try {
    const v = localStorage.getItem(STORAGE_KEY)
    return v === 'light' || v === 'dark' ? v : 'system'
  } catch {
    return 'system'
  }
}

// Module level: one theme for the whole app
const mode = ref<ThemeMode>(stored())

watchEffect(() => {
  const root = document.documentElement
  if (mode.value === 'system') delete root.dataset.theme
  else root.dataset.theme = mode.value
  try {
    if (mode.value === 'system') localStorage.removeItem(STORAGE_KEY)
    else localStorage.setItem(STORAGE_KEY, mode.value)
  } catch {
    /* ignore */
  }
})

export function useTheme() {
  function isDark(): boolean {
    if (mode.value !== 'system') return mode.value === 'dark'
    return window.matchMedia('(prefers-color-scheme: dark)').matches
  }
  function toggle(): void {
    mode.value = isDark() ? 'light' : 'dark'
  }
  return { mode, isDark, toggle }
}
