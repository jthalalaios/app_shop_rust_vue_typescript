<script setup lang="ts">
import EmptyState from '@/components/EmptyState.vue'
</script>

<template>
  <div class="container page">
    <EmptyState :title="$t('empty.forbidden_title')" :text="$t('empty.forbidden_text')">
      <RouterLink to="/" class="btn btn-primary">{{ $t('common.back_to_store') }}</RouterLink>
    </EmptyState>
  </div>
</template>
