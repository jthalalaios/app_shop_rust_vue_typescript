import { onBeforeUnmount, ref, watch, type Ref } from 'vue'

/** A copy of `source` that only updates after `delay` ms without changes */
export function useDebounced<T>(source: Ref<T>, delay = 350): Ref<T> {
  const debounced = ref(source.value) as Ref<T>
  let timer: ReturnType<typeof setTimeout> | undefined
  watch(source, (value) => {
    clearTimeout(timer)
    timer = setTimeout(() => (debounced.value = value), delay)
  })
  onBeforeUnmount(() => clearTimeout(timer))
  return debounced
}
