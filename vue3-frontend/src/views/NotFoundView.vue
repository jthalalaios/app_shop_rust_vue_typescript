<script setup lang="ts">
import EmptyState from '@/components/EmptyState.vue'
</script>

<template>
  <div class="container page">
    <EmptyState title="Page not found" text="The page you are looking for does not exist.">
      <RouterLink to="/" class="btn btn-primary">Back to the store</RouterLink>
    </EmptyState>
  </div>
</template>
