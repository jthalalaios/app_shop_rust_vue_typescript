<script setup lang="ts">
const props = defineProps<{ modelValue: number; max: number; min?: number; label?: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: number] }>()

function set(value: number): void {
  const min = props.min ?? 1
  const next = Math.max(min, Math.min(props.max, Number.isFinite(value) ? Math.floor(value) : min))
  emit('update:modelValue', next)
}
</script>

<template>
  <div class="stepper" role="group" :aria-label="label ?? $t('product.quantity')">
    <button type="button" :aria-label="$t('product.decrease')" :disabled="modelValue <= (min ?? 1)" @click="set(modelValue - 1)">−</button>
    <input :value="modelValue" type="number" inputmode="numeric" :min="min ?? 1" :max="max" :aria-label="label ?? $t('product.quantity')" @change="set(Number(($event.target as HTMLInputElement).value))" />
    <button type="button" :aria-label="$t('product.increase')" :disabled="modelValue >= max" @click="set(modelValue + 1)">+</button>
  </div>
</template>

<style scoped>
.stepper {
  display: inline-flex;
  align-items: center;
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  overflow: hidden;
  background: var(--surface);
}

.stepper button {
  width: 36px;
  height: 38px;
  border: 0;
  background: var(--surface-2);
  color: var(--text);
  font-size: 1.1rem;
  cursor: pointer;
}

.stepper button:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.stepper input {
  width: 52px;
  height: 38px;
  border: 0;
  text-align: center;
  font: inherit;
  font-weight: 700;
  color: var(--text);
  background: transparent;
  -moz-appearance: textfield;
  appearance: textfield;
}

.stepper input::-webkit-inner-spin-button,
.stepper input::-webkit-outer-spin-button {
  -webkit-appearance: none;
}
</style>
