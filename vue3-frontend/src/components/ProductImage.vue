<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = defineProps<{
  name: string
  imageUrl: string | null
  category: string
  size?: 'card' | 'large' | 'thumb'
}>()

const failed = ref(false)
watch(
  () => props.imageUrl,
  () => (failed.value = false),
)

// Deterministic gradient per category: a pleasant placeholder when there is no photo
const PALETTES: [string, string][] = [
  ['#6366f1', '#a855f7'],
  ['#0ea5e9', '#22d3ee'],
  ['#f97316', '#facc15'],
  ['#ec4899', '#f43f5e'],
  ['#10b981', '#84cc16'],
  ['#8b5cf6', '#ec4899'],
  ['#14b8a6', '#3b82f6'],
  ['#f59e0b', '#ef4444'],
]

const gradient = computed(() => {
  let hash = 0
  for (const ch of props.category) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0
  const [a, b] = PALETTES[hash % PALETTES.length] ?? PALETTES[0]!
  return `linear-gradient(135deg, ${a}, ${b})`
})

const initials = computed(() =>
  props.name
    .split(/\s+/)
    .filter((w) => /^[A-Za-z]/.test(w))
    .slice(0, 2)
    .map((w) => w.charAt(0).toUpperCase())
    .join(''),
)
</script>

<template>
  <div class="product-image" :class="size ?? 'card'">
    <img v-if="imageUrl && !failed" :src="imageUrl" :alt="name" loading="lazy" decoding="async" referrerpolicy="no-referrer" @error="failed = true" />
    <div v-else class="placeholder" :style="{ background: gradient }" role="img" :aria-label="name">
      <span class="initials">{{ initials }}</span>
      <span class="category">{{ category }}</span>
    </div>
  </div>
</template>

<style scoped>
.product-image {
  position: relative;
  overflow: hidden;
  background: var(--surface-2);
  aspect-ratio: 4 / 3;
}

.product-image.large {
  aspect-ratio: 1 / 1;
  border-radius: var(--radius-lg);
}

.product-image.thumb {
  width: 56px;
  height: 56px;
  aspect-ratio: auto;
  border-radius: var(--radius-sm);
  flex-shrink: 0;
}

img {
  width: 100%;
  height: 100%;
  object-fit: cover;
}

.placeholder {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  color: rgb(255 255 255 / 0.95);
}

.placeholder::after {
  content: '';
  position: absolute;
  inset: 0;
  background: radial-gradient(circle at 30% 20%, rgb(255 255 255 / 0.35), transparent 55%);
}

.initials {
  font-size: 2.6rem;
  font-weight: 900;
  letter-spacing: 0.04em;
  text-shadow: 0 6px 18px rgb(0 0 0 / 0.18);
}

.large .initials {
  font-size: 5rem;
}

.thumb .initials {
  font-size: 1rem;
}

.category {
  position: absolute;
  bottom: 10px;
  left: 12px;
  font-size: 0.7rem;
  font-weight: 700;
  text-transform: uppercase;
  letter-spacing: 0.08em;
  opacity: 0.85;
}

.thumb .category {
  display: none;
}
</style>
