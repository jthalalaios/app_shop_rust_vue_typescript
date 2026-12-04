import { onBeforeUnmount } from 'vue'

import { isAbort } from '@/api/http'

/**
 * Runs async loads so that only the latest one wins: starting a new load aborts the previous
 * request, so a slow old response can never overwrite newer results (search-as-you-type).
 */
export function useLatest() {
  let controller: AbortController | null = null
  onBeforeUnmount(() => controller?.abort())

  return async function run<T>(load: (signal: AbortSignal) => Promise<T>): Promise<T | undefined> {
    controller?.abort()
    controller = new AbortController()
    const signal = controller.signal
    try {
      return await load(signal)
    } catch (err) {
      if (signal.aborted || isAbort(err)) return undefined
      throw err
    }
  }
}
