<script setup lang="ts">
const year = new Date().getFullYear()
</script>

<template>
  <footer class="footer">
    <div class="container footer-inner">
      <span>© {{ year }} {{ $t('app.name') }}</span>
      <nav class="row" :aria-label="$t('nav.footer')">
        <RouterLink to="/products">{{ $t('nav.products') }}</RouterLink>
        <RouterLink to="/orders">{{ $t('nav.orders') }}</RouterLink>
        <RouterLink to="/account">{{ $t('nav.account') }}</RouterLink>
      </nav>
    </div>
  </footer>
</template>

<style scoped>
.footer {
  border-top: 1px solid var(--border);
  background: var(--surface);
  color: var(--text-muted);
  font-size: 0.9rem;
}

.footer-inner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  padding-top: 24px;
  padding-bottom: 24px;
}

.footer a {
  color: var(--text-muted);
}
</style>
