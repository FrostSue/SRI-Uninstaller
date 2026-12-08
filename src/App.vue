<script setup lang="ts">
import { ref, onMounted, computed } from 'vue'
import { invoke } from '@tauri-apps/api/core'

interface AppInfo {
  id: string
  name: string
  version: string | null
  publisher: string | null
  install_location: string | null
  install_date: string | null
  uninstall_string: string | null
  quiet_uninstall_string: string | null
  estimated_size_kb: number | null
  source: 'HklmX64' | 'HklmX86' | 'Hkcu'
}

const apps = ref<AppInfo[]>([])
const loading = ref(false)
const error = ref<string | null>(null)
const search = ref('')
const selected = ref<AppInfo | null>(null)

const filtered = computed(() => {
  const q = search.value.toLowerCase()
  if (!q) return apps.value
  return apps.value.filter(a =>
    a.name.toLowerCase().includes(q) ||
    (a.publisher?.toLowerCase().includes(q) ?? false)
  )
})

function formatSize(kb: number | null): string {
  if (!kb) return '—'
  if (kb < 1024) return `${kb} KB`
  if (kb < 1024 * 1024) return `${(kb / 1024).toFixed(1)} MB`
  return `${(kb / 1024 / 1024).toFixed(2)} GB`
}

async function loadApps() {
  loading.value = true
  error.value = null
  try {
    apps.value = await invoke<AppInfo[]>('get_installed_apps')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

onMounted(loadApps)
</script>

<template>
  <div class="layout">
    <aside class="sidebar">
      <div class="sidebar-header">
        <h1>SRI Uninstaller</h1>
        <span class="count">{{ filtered.length }} apps</span>
      </div>
      <input
        v-model="search"
        class="search"
        placeholder="Search apps..."
        type="search"
      />
      <div v-if="loading" class="state">Loading...</div>
      <div v-else-if="error" class="state error">{{ error }}</div>
      <ul v-else class="app-list">
        <li
          v-for="app in filtered"
          :key="app.id"
          :class="['app-item', { active: selected?.id === app.id }]"
          @click="selected = app"
        >
          <span class="app-name">{{ app.name }}</span>
          <span class="app-size">{{ formatSize(app.estimated_size_kb) }}</span>
        </li>
      </ul>
    </aside>

    <main class="detail">
      <div v-if="!selected" class="empty">
        Select an app to see details
      </div>
      <div v-else class="detail-card">
        <h2>{{ selected.name }}</h2>
        <table class="info-table">
          <tbody>
            <tr v-if="selected.version">
              <td>Version</td><td>{{ selected.version }}</td>
            </tr>
            <tr v-if="selected.publisher">
              <td>Publisher</td><td>{{ selected.publisher }}</td>
            </tr>
            <tr v-if="selected.install_location">
              <td>Location</td><td>{{ selected.install_location }}</td>
            </tr>
            <tr v-if="selected.install_date">
              <td>Installed</td><td>{{ selected.install_date }}</td>
            </tr>
            <tr>
              <td>Size</td><td>{{ formatSize(selected.estimated_size_kb) }}</td>
            </tr>
            <tr>
              <td>Source</td><td>{{ selected.source }}</td>
            </tr>
          </tbody>
        </table>
        <div class="actions">
          <button class="btn-uninstall" disabled>Uninstall (coming soon)</button>
        </div>
      </div>
    </main>
  </div>
</template>

<style>
* { box-sizing: border-box; margin: 0; padding: 0; }

body {
  font-family: 'Segoe UI', system-ui, sans-serif;
  background: #0f0f0f;
  color: #e0e0e0;
  height: 100vh;
  overflow: hidden;
}

.layout {
  display: flex;
  height: 100vh;
}

.sidebar {
  width: 320px;
  min-width: 220px;
  border-right: 1px solid #2a2a2a;
  display: flex;
  flex-direction: column;
  background: #141414;
}

.sidebar-header {
  padding: 16px;
  border-bottom: 1px solid #2a2a2a;
  display: flex;
  align-items: baseline;
  gap: 8px;
}

.sidebar-header h1 {
  font-size: 15px;
  font-weight: 600;
  color: #fff;
}

.count {
  font-size: 12px;
  color: #666;
}

.search {
  margin: 10px;
  padding: 7px 10px;
  background: #1e1e1e;
  border: 1px solid #2a2a2a;
  border-radius: 6px;
  color: #e0e0e0;
  font-size: 13px;
  outline: none;
}

.search:focus { border-color: #4a90d9; }

.app-list {
  list-style: none;
  overflow-y: auto;
  flex: 1;
}

.app-item {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 9px 14px;
  cursor: pointer;
  border-bottom: 1px solid #1c1c1c;
  gap: 8px;
}

.app-item:hover { background: #1e1e1e; }
.app-item.active { background: #1a3a5c; }

.app-name {
  font-size: 13px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.app-size {
  font-size: 11px;
  color: #666;
  flex-shrink: 0;
}

.detail {
  flex: 1;
  padding: 32px;
  overflow-y: auto;
}

.empty {
  color: #555;
  font-size: 14px;
  margin-top: 40px;
  text-align: center;
}

.detail-card h2 {
  font-size: 20px;
  margin-bottom: 20px;
}

.info-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 14px;
}

.info-table td {
  padding: 8px 12px;
  border-bottom: 1px solid #1e1e1e;
  vertical-align: top;
}

.info-table td:first-child {
  color: #888;
  width: 120px;
  white-space: nowrap;
}

.actions { margin-top: 24px; }

.btn-uninstall {
  padding: 8px 20px;
  background: #c0392b;
  color: #fff;
  border: none;
  border-radius: 6px;
  font-size: 14px;
  cursor: pointer;
}

.btn-uninstall:disabled {
  background: #3a2020;
  color: #666;
  cursor: not-allowed;
}

.state { padding: 20px; color: #888; font-size: 13px; }
.state.error { color: #e74c3c; }
</style>
