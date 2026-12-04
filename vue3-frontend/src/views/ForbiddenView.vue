<script setup lang="ts">
import EmptyState from '@/components/EmptyState.vue'
</script>

<template>
  <div class="container page">
    <EmptyState title="Access denied" text="Your account does not have permission to open this page.">
      <RouterLink to="/" class="btn btn-primary">Back to the store</RouterLink>
    </EmptyState>
  </div>
</template>
