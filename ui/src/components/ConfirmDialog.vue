<script setup lang="ts">
import { onMounted, ref } from 'vue'
import type { DialogOptions } from '../composables/useDialog'

defineProps<{ options: DialogOptions }>()
const emit = defineEmits<{ answer: [ok: boolean] }>()

const element = ref<HTMLDialogElement | null>(null)
onMounted(() => element.value?.showModal())
</script>

<template>
  <!-- The close event covers Escape. -->
  <dialog
    ref="element"
    class="modal"
    aria-labelledby="modal-title"
    @close="emit('answer', false)"
    @click.self="emit('answer', false)"
  >
    <div class="modal-box">
      <p id="modal-title" class="modal-title">{{ options.title }}</p>
      <p class="modal-msg">{{ options.message }}</p>
      <ul v-if="options.paths" class="modal-paths">
        <li v-for="path in options.paths" :key="path">{{ path }}</li>
      </ul>
      <div class="modal-actions">
        <button v-if="!options.notice" class="modal-cancel" autofocus @click="emit('answer', false)">Cancel</button>
        <button
          :class="['modal-confirm', { danger: options.danger }]"
          @click="emit('answer', true)"
        >{{ options.confirmLabel ?? 'OK' }}</button>
      </div>
    </div>
  </dialog>
</template>

<style scoped>
.modal {
  margin: auto;
  background: var(--bg2);
  color: var(--text);
  border: 1px solid var(--border2);
  border-radius: 8px;
  min-width: 320px;
  max-width: min(640px, 90vw);
  box-shadow: 0 8px 32px rgba(0,0,0,.6);
}
.modal::backdrop { background: rgba(0,0,0,.55); }
.modal-box {
  padding: 24px 28px 20px;
  display: flex; flex-direction: column; gap: 12px;
}
.modal-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
  overflow-wrap: anywhere;
}
.modal-msg {
  max-width: 460px;
  font-size: 13px;
  color: var(--text2);
  line-height: 1.5;
  white-space: pre-line;
  overflow-wrap: anywhere;
}
.modal-paths {
  list-style: none;
  max-height: 40vh;
  overflow-y: auto;
  background: var(--bg);
  border: 1px solid var(--border2);
  border-radius: 5px;
  font-size: 11px;
  font-family: 'Cascadia Code', 'Consolas', monospace;
  color: var(--text);
  word-break: break-all;
  user-select: text;
}
.modal-paths li { padding: 6px 10px; border-bottom: 1px solid var(--border); }
.modal-paths li:last-child { border-bottom: none; }
.modal-actions {
  display: flex; gap: 8px; justify-content: flex-end;
  margin-top: 4px;
}
.modal-cancel {
  padding: 6px 16px;
  background: var(--bg3);
  color: var(--text2);
  border: 1px solid var(--border2);
  border-radius: 5px;
  font-size: 13px;
  cursor: pointer;
}
.modal-cancel:hover { background: var(--border2); color: var(--text); }
.modal-confirm {
  padding: 6px 16px;
  background: var(--accent);
  color: #fff;
  border: none;
  border-radius: 5px;
  font-size: 13px;
  cursor: pointer;
}
.modal-confirm:hover { background: var(--accent2); }
.modal-confirm.danger { background: var(--red); }
.modal-confirm.danger:hover { background: var(--red2); }
</style>
