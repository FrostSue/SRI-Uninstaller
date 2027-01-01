<script setup lang="ts">
import type { UninstallSession } from '../composables/useUninstallSession'

const props = defineProps<{ session: UninstallSession }>()

// The session object never changes, only the refs inside it.
const {
  app, state, deleting, busy, confirmedRemoved, notice, leftovers, foundNothing, selected,
  check, scan, toggle, toggleAll, remove, restartAsAdmin, dismiss, needsAdmin, failureText,
} = props.session
</script>

<template>
  <div v-if="app" :class="['lo-panel', { pending: !confirmedRemoved }]">
    <div class="lo-header">
      <span class="lo-title">{{ confirmedRemoved ? '✓ Removed:' : 'Uninstaller started:' }} <strong>{{ app.name }}</strong></span>
      <div class="lo-actions">
        <button v-if="!confirmedRemoved" class="btn-scan" :disabled="busy" @click="check">
          {{ state === 'checking' ? 'Checking…' : 'Check again' }}
        </button>
        <button
          class="btn-scan"
          :disabled="busy || !confirmedRemoved"
          :title="confirmedRemoved ? undefined : 'Available once the program is removed'"
          @click="scan"
        >{{ state === 'scanning' ? 'Scanning…' : state === 'scanned' ? 'Scan again' : 'Scan for leftovers' }}</button>
        <span v-if="state === 'scanned' && foundNothing" class="lo-clean">✓ No leftovers found</span>
      </div>
      <button class="btn-dismiss" title="Dismiss" :disabled="busy" @click="dismiss">×</button>
    </div>

    <p v-if="!confirmedRemoved && !notice" class="lo-notice">
      Finish the uninstaller, then check again. Leftovers can be scanned once Windows no longer lists the program.
    </p>
    <p v-if="notice" :class="['lo-notice', { err: notice.error }]" role="status">{{ notice.text }}</p>

    <template v-if="state === 'scanned' && leftovers.length > 0">
      <div v-if="leftovers.some(needsAdmin)" class="lo-admin">
        <span>Some items need administrator rights to delete.</span>
        <button class="btn-scan" :disabled="busy" @click="restartAsAdmin">Restart as administrator…</button>
      </div>
      <div class="lo-toolbar">
        <label class="lo-select-all">
          <input
            type="checkbox"
            :checked="selected.size === leftovers.length"
            :indeterminate="selected.size > 0 && selected.size < leftovers.length"
            :disabled="busy"
            @change="toggleAll"
          />
          Select All ({{ selected.size }} / {{ leftovers.length }})
        </label>
        <button
          class="btn-lo-del-sel"
          :disabled="selected.size === 0 || busy"
          @click="remove(leftovers.filter(item => selected.has(item.id)))"
        >{{ deleting ? 'Deleting…' : `Delete Selected (${selected.size})` }}</button>
      </div>
      <ul class="lo-list">
        <li v-for="item in leftovers" :key="item.id" :class="['lo-item', { selected: selected.has(item.id) }]">
          <input
            type="checkbox"
            class="lo-check"
            :aria-label="item.path"
            :checked="selected.has(item.id)"
            :disabled="busy"
            @change="toggle(item.id)"
          />
          <span :class="['lo-kind', item.kind]">{{ item.kind.replace('_', ' ') }}</span>
          <div class="lo-info">
            <span class="lo-desc">
              {{ item.description }}
              <span v-if="needsAdmin(item)" class="lo-needs-admin">Needs administrator</span>
            </span>
            <span class="lo-path">{{ item.path }}</span>
            <span v-if="failureText(item)" class="lo-failure">Not deleted: {{ failureText(item) }}</span>
          </div>
          <button class="btn-lo-del" :disabled="busy" @click="remove([item])">Delete</button>
        </li>
      </ul>
    </template>
  </div>
</template>

<style scoped>
.lo-panel {
  background: #0e1a0e;
  border-bottom: 1px solid #1a3a1a;
  flex-shrink: 0;
}
.lo-panel.pending { background: var(--bg2); border-color: var(--border2); }

.lo-header {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 16px;
}

.lo-title { font-size: 12px; color: #4caf50; min-width: 0; overflow-wrap: anywhere; }
.lo-title strong { color: #81c784; }
.pending .lo-title { color: var(--text2); }
.pending .lo-title strong { color: var(--text); }

.lo-actions { display: flex; align-items: center; gap: 8px; flex: 1; flex-shrink: 0; }

.lo-clean { font-size: 12px; color: #4caf50; }

.lo-notice { padding: 0 16px 10px; font-size: 12px; line-height: 1.5; color: var(--text2); overflow-wrap: anywhere; }
.lo-notice.err { color: #e74c3c; }

.btn-scan {
  padding: 4px 12px;
  background: #1a3a1a;
  border: 1px solid #2a5a2a;
  border-radius: 4px;
  color: #81c784;
  font-size: 12px;
  white-space: nowrap;
  cursor: pointer;
  transition: background .15s;
}
.btn-scan:hover:not(:disabled) { background: #1f451f; }
.btn-scan:disabled { opacity: .4; cursor: not-allowed; }

.btn-dismiss {
  background: none;
  border: none;
  color: var(--text3);
  font-size: 16px;
  cursor: pointer;
  padding: 0 4px;
  line-height: 1;
  flex-shrink: 0;
}
.btn-dismiss:hover:not(:disabled) { color: var(--text); }
.btn-dismiss:disabled { opacity: .4; cursor: not-allowed; }

.lo-admin {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 7px 16px;
  border-top: 1px solid #1a3a1a;
  font-size: 12px;
  color: #d4a855;
}

.lo-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 7px 16px;
  background: #0a1a0a;
  border-top: 1px solid #1a3a1a;
  gap: 12px;
}

.lo-select-all {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  color: var(--text2);
  cursor: pointer;
  user-select: none;
}
.lo-select-all input { cursor: pointer; accent-color: var(--accent); }

.btn-lo-del-sel {
  padding: 4px 14px;
  background: var(--red);
  color: #fff;
  border: none;
  border-radius: 4px;
  font-size: 12px;
  cursor: pointer;
  flex-shrink: 0;
}
.btn-lo-del-sel:hover:not(:disabled) { background: var(--red2); }
.btn-lo-del-sel:disabled { opacity: .4; cursor: not-allowed; }

.lo-list { list-style: none; border-top: 1px solid #1a3a1a; }

.lo-item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 8px 16px;
  border-bottom: 1px solid #1a3a1a;
  transition: background .1s;
}
.lo-item.selected { background: rgba(75, 143, 212, .07); }
.lo-item:last-child { border-bottom: none; }

.lo-check { margin-top: 3px; cursor: pointer; accent-color: var(--accent); flex-shrink: 0; }

.lo-kind {
  flex-shrink: 0;
  font-size: 10px;
  font-weight: 600;
  padding: 2px 6px;
  border-radius: 3px;
  margin-top: 1px;
  text-transform: uppercase;
  letter-spacing: .3px;
}
.lo-kind.registry_key,
.lo-kind.registry_value { background: #2a1a0a; color: #d4a855; }
.lo-kind.folder { background: #0a1a2a; color: #5ba4d4; }
.lo-kind.file   { background: #1a0a2a; color: #a07ad4; }

.lo-info { flex: 1; min-width: 0; }
.lo-desc { display: block; font-size: 12px; color: var(--text); }
.lo-needs-admin {
  margin-left: 6px;
  padding: 1px 6px;
  border-radius: 3px;
  background: #2a2a1a;
  color: #c8b400;
  font-size: 10px;
}
.lo-path {
  display: block;
  font-size: 11px;
  color: var(--text3);
  font-family: 'Cascadia Code', 'Consolas', monospace;
  word-break: break-all;
  margin-top: 2px;
}
.lo-failure { display: block; margin-top: 3px; font-size: 11px; color: #e74c3c; overflow-wrap: anywhere; }

.btn-lo-del {
  flex-shrink: 0;
  padding: 3px 10px;
  background: #2a0a0a;
  border: 1px solid #4a1a1a;
  border-radius: 4px;
  color: #e88;
  font-size: 11px;
  cursor: pointer;
  transition: background .15s;
}
.btn-lo-del:hover:not(:disabled) { background: #3a1010; }
.btn-lo-del:disabled { opacity: .4; cursor: not-allowed; }
</style>
