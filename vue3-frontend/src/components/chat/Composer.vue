<script setup lang="ts">
// Message input: Enter sends, Shift+Enter adds a line. The text is kept when sending fails, so
// nothing typed is lost to a cooldown or a dropped connection.
import { computed, ref } from 'vue'

import { ApiError } from '@/api/http'
import { useToastStore } from '@/stores/toast'

const props = defineProps<{
  send: (body: string) => Promise<void>
  maxLength: number
  placeholder: string
  label: string
  /** Why sending is not possible right now (shown instead of the button text) */
  blockedReason?: string | null
  disabled?: boolean
}>()

const toast = useToastStore()
const text = ref('')
const sending = ref(false)
const error = ref('')

const remaining = computed(() => props.maxLength - [...text.value].length)
const canSend = computed(() => !sending.value && !props.disabled && !props.blockedReason && text.value.trim().length > 0 && remaining.value >= 0)

async function submit(): Promise<void> {
  if (!canSend.value) return
  sending.value = true
  error.value = ''
  try {
    await props.send(text.value.trim())
    text.value = ''
  } catch (err) {
    if (err instanceof ApiError) error.value = err.field('body') ?? err.display
    else toast.error(err)
  } finally {
    sending.value = false
  }
}

function onKey(event: KeyboardEvent): void {
  if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
    event.preventDefault()
    void submit()
  }
}
</script>

<template>
  <form class="composer" @submit.prevent="submit">
    <label class="sr-only" :for="`composer-${label}`">{{ label }}</label>
    <textarea
      :id="`composer-${label}`"
      v-model="text"
      class="textarea"
      rows="2"
      :placeholder="placeholder"
      :maxlength="maxLength * 2"
      :disabled="disabled"
      :aria-invalid="!!error || remaining < 0"
      @keydown="onKey"
    />
    <div class="bar">
      <span class="small" :class="remaining < 0 ? 'field-error' : 'muted'" aria-live="polite">
        <template v-if="error">{{ error }}</template>
        <template v-else-if="remaining < 50">{{ $t('chat.chars_left', { count: remaining }) }}</template>
      </span>
      <button class="btn btn-primary btn-sm" type="submit" :disabled="!canSend">
        {{ blockedReason ?? (sending ? $t('common.sending') : $t('common.send')) }}
      </button>
    </div>
  </form>
</template>

<style scoped>
.composer {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 12px 16px 16px;
  border-top: 1px solid var(--border);
}

.composer .textarea {
  min-height: 0;
  resize: none;
}

.bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.small {
  font-size: 0.82rem;
  margin: 0;
}
</style>
