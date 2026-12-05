<script setup lang="ts">
// Mute a user in the global chat for a while (or until unmuted). The API decides who may mute
// whom; the dialog only asks for how long and why.
import { computed, ref, watch } from 'vue'

import { ApiError } from '@/api/http'
import ModalDialog from '@/components/ModalDialog.vue'
import { t, tn } from '@/i18n'
import { useChatStore } from '@/stores/chat'
import { useToastStore } from '@/stores/toast'

const props = defineProps<{ target: { id: number; name: string } | null }>()
const emit = defineEmits<{ close: []; muted: [] }>()

const chat = useChatStore()
const toast = useToastStore()

const DURATIONS = [15, 60, 24 * 60, 7 * 24 * 60, 30 * 24 * 60] as const
const minutes = ref<number | null>(60)
const reason = ref('')
const saving = ref(false)
const error = ref('')

watch(
  () => props.target,
  () => {
    minutes.value = 60
    reason.value = ''
    error.value = ''
  },
)

function label(m: number): string {
  if (m % (24 * 60) === 0) return tn('chat.days', m / (24 * 60))
  if (m % 60 === 0) return tn('chat.hours', m / 60)
  return tn('chat.minutes', m)
}

const options = computed(() => [...DURATIONS.map((m) => ({ value: m as number | null, label: label(m) })), { value: null, label: t('chat.forever') }])

async function submit(): Promise<void> {
  if (!props.target || saving.value) return
  saving.value = true
  error.value = ''
  try {
    await chat.mute(props.target.id, minutes.value, reason.value.trim() || null)
    toast.success(t('chat.muted_user', { name: props.target.name }))
    emit('muted')
    emit('close')
  } catch (err) {
    error.value = err instanceof ApiError ? (err.field('reason') ?? err.field('minutes') ?? err.display) : t('errors.generic')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <ModalDialog :open="target !== null" :title="target ? $t('chat.mute_title', { name: target.name }) : ''" @close="emit('close')">
    <form class="stack" novalidate @submit.prevent="submit">
      <div class="field">
        <label for="mute-duration">{{ $t('chat.duration') }}</label>
        <select id="mute-duration" v-model="minutes" class="select">
          <option v-for="o in options" :key="String(o.value)" :value="o.value">{{ o.label }}</option>
        </select>
      </div>
      <div class="field">
        <label for="mute-reason">{{ $t('chat.reason') }}</label>
        <input id="mute-reason" v-model="reason" class="input" maxlength="200" />
      </div>
      <p v-if="error" class="field-error" role="alert">{{ error }}</p>
      <div class="row end">
        <button class="btn" type="button" @click="emit('close')">{{ $t('common.cancel') }}</button>
        <button class="btn btn-danger" type="submit" :disabled="saving">{{ $t('chat.mute') }}</button>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
.end {
  justify-content: flex-end;
}
</style>
