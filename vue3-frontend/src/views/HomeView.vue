<script setup lang="ts">
import { onMounted, ref } from 'vue'

import { catalogApi } from '@/api'
import type { Category, Product } from '@/api/types'
import ProductCard from '@/components/ProductCard.vue'
import ProductGridSkeleton from '@/components/ProductGridSkeleton.vue'
import { t } from '@/i18n'
import { useToastStore } from '@/stores/toast'

const toast = useToastStore()
const categories = ref<Category[]>([])
const newest = ref<Product[]>([])
const deals = ref<Product[]>([])
const loading = ref(true)

onMounted(async () => {
  try {
    const [cats, latest, cheap] = await Promise.all([
      catalogApi.categories(),
      catalogApi.products({ per_page: 8, sort: 'newest', in_stock: true }),
      catalogApi.products({ per_page: 4, sort: 'price_asc', in_stock: true }),
    ])
    categories.value = cats
    newest.value = latest.data
    deals.value = cheap.data
  } catch (err) {
    toast.error(err, t('home.load_failed'))
  } finally {
    loading.value = false
  }
})
</script>

<template>
  <div>
    <section class="hero">
      <div class="container hero-inner">
        <div class="hero-copy">
          <span class="badge badge-primary">{{ $t('home.badge') }}</span>
          <h1>{{ $t('home.title_1') }}<br />{{ $t('home.title_2') }}</h1>
          <p>{{ $t('home.lead') }}</p>
          <div class="row">
            <RouterLink to="/products" class="btn btn-primary btn-lg">{{ $t('home.shop_all') }}</RouterLink>
            <RouterLink to="/products?sort=price_asc" class="btn btn-lg">{{ $t('home.best_prices') }}</RouterLink>
          </div>
        </div>
        <div class="hero-art" aria-hidden="true">
          <div class="blob b1" />
          <div class="blob b2" />
          <div class="blob b3" />
        </div>
      </div>
    </section>

    <div class="container page">
      <section class="section">
        <div class="page-head">
          <h2>{{ $t('home.by_category') }}</h2>
          <RouterLink to="/products">{{ $t('home.view_all') }}</RouterLink>
        </div>
        <div class="categories">
          <template v-if="loading">
            <div v-for="i in 8" :key="i" class="skeleton" style="height: 82px; border-radius: 14px" />
          </template>
          <RouterLink
            v-for="c in categories"
            v-else
            :key="c.id"
            class="category-card card"
            :to="{ name: 'catalog', query: { category: c.id } }"
          >
            <strong>{{ c.name }}</strong>
            <span class="muted">{{ $tn('home.products_count', c.product_count) }}</span>
          </RouterLink>
        </div>
      </section>

      <section class="section">
        <div class="page-head">
          <h2>{{ $t('home.new_arrivals') }}</h2>
          <RouterLink to="/products?sort=newest">{{ $t('home.see_more') }}</RouterLink>
        </div>
        <ProductGridSkeleton v-if="loading" :count="8" />
        <div v-else class="product-grid">
          <ProductCard v-for="p in newest" :key="p.id" :product="p" />
        </div>
      </section>

      <section class="section">
        <div class="page-head">
          <h2>{{ $t('home.best_deals') }}</h2>
          <RouterLink to="/products?sort=price_asc">{{ $t('home.see_more') }}</RouterLink>
        </div>
        <ProductGridSkeleton v-if="loading" :count="4" />
        <div v-else class="product-grid">
          <ProductCard v-for="p in deals" :key="p.id" :product="p" />
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.hero {
  position: relative;
  overflow: hidden;
  background:
    radial-gradient(1200px 400px at 10% -10%, color-mix(in srgb, var(--primary) 22%, transparent), transparent),
    radial-gradient(900px 400px at 100% 0%, color-mix(in srgb, var(--accent) 18%, transparent), transparent);
  border-bottom: 1px solid var(--border);
}

.hero-inner {
  display: grid;
  grid-template-columns: 1.2fr 1fr;
  align-items: center;
  gap: 32px;
  padding-top: 56px;
  padding-bottom: 56px;
}

.hero h1 {
  font-size: clamp(2rem, 4.5vw, 3.2rem);
  font-weight: 900;
  margin: 16px 0 12px;
  background: linear-gradient(120deg, var(--text), var(--primary));
  -webkit-background-clip: text;
  background-clip: text;
  color: transparent;
}

.hero p {
  font-size: 1.1rem;
  color: var(--text-muted);
  max-width: 520px;
  margin: 0 0 24px;
}

.hero-art {
  position: relative;
  height: 280px;
}

.blob {
  position: absolute;
  border-radius: 32px;
  box-shadow: var(--shadow-lg);
  animation: float 7s ease-in-out infinite;
}

.b1 {
  inset: 10% 30% 25% 5%;
  background: linear-gradient(135deg, #6366f1, #a855f7);
  transform: rotate(-8deg);
}

.b2 {
  inset: 35% 5% 5% 40%;
  background: linear-gradient(135deg, #ec4899, #f97316);
  transform: rotate(10deg);
  animation-delay: -2s;
}

.b3 {
  inset: 0 10% 60% 55%;
  background: linear-gradient(135deg, #10b981, #0ea5e9);
  transform: rotate(4deg);
  animation-delay: -4s;
}

@keyframes float {
  50% {
    translate: 0 -12px;
  }
}

.section {
  margin-bottom: 44px;
}

.categories {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
  gap: 14px;
}

.category-card {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 18px;
  color: var(--text);
  transition: transform 0.2s var(--ease), box-shadow 0.2s, border-color 0.2s;
}

.category-card:hover {
  text-decoration: none;
  transform: translateY(-3px);
  box-shadow: var(--shadow);
  border-color: var(--primary);
}

@media (max-width: 800px) {
  .hero-inner {
    grid-template-columns: 1fr;
    padding-top: 36px;
    padding-bottom: 36px;
  }

  .hero-art {
    display: none;
  }
}
</style>
