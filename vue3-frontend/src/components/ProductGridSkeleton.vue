<script setup lang="ts">
defineProps<{ count?: number }>()
</script>

<template>
  <div class="product-grid" aria-busy="true" :aria-label="$t('common.loading')">
    <div v-for="i in count ?? 8" :key="i" class="card sk-card">
      <div class="skeleton sk-media" />
      <div class="sk-body">
        <div class="skeleton" style="width: 40%; height: 10px" />
        <div class="skeleton" style="width: 85%; height: 16px" />
        <div class="skeleton" style="width: 70%; height: 12px" />
        <div class="skeleton" style="width: 35%; height: 20px; margin-top: 10px" />
      </div>
    </div>
  </div>
</template>

<style scoped>
.sk-card {
  overflow: hidden;
}

.sk-media {
  aspect-ratio: 4 / 3;
  border-radius: 0;
}

.sk-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 16px;
}
</style>
