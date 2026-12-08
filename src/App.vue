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
  category: 'Regular' | 'System' | 'Steam' | 'Epic'
  icon_path: string | null
}

const apps = ref<AppInfo[]>([])
const loading = ref(false)
const error = ref<string | null>(null)
const search = ref('')
const selected = ref<AppInfo | null>(null)
const selectedIcon = ref<string | null>(null)
const activeTab = ref<'apps' | 'system' | 'steam' | 'epic' | 'all'>('apps')
const uninstalling = ref(false)

const BADGE_COLORS = [
  '#3b6ea5', '#5a7a3a', '#7a3a5a', '#3a7a7a',
  '#7a5a3a', '#5a3a7a', '#3a5a3a', '#7a3a3a',
]
function badgeColor(name: string): string {
  return BADGE_COLORS[name.charCodeAt(0) % BADGE_COLORS.length]
}

function formatSize(kb: number | null): string {
  if (!kb) return '—'
  if (kb < 1024) return `${kb} KB`
  if (kb < 1024 * 1024) return `${(kb / 1024).toFixed(1)} MB`
  return `${(kb / 1024 / 1024).toFixed(2)} GB`
}

function sourceLabel(s: AppInfo['source']): string {
  if (s === 'HklmX64') return 'System (x64)'
  if (s === 'HklmX86') return 'System (x86)'
  return 'Current User'
}

function categoryLabel(c: AppInfo['category']): string {
  if (c === 'System') return 'System Component'
  if (c === 'Steam') return 'Steam'
  if (c === 'Epic') return 'Epic Games'
  return ''
}

const counts = computed(() => ({
  apps:   apps.value.filter(a => a.category === 'Regular').length,
  system: apps.value.filter(a => a.category === 'System').length,
  steam:  apps.value.filter(a => a.category === 'Steam').length,
  epic:   apps.value.filter(a => a.category === 'Epic').length,
  all:    apps.value.length,
}))

const tabApps = computed(() => {
  if (activeTab.value === 'all') return apps.value
  if (activeTab.value === 'apps') return apps.value.filter(a => a.category === 'Regular')
  if (activeTab.value === 'system') return apps.value.filter(a => a.category === 'System')
  if (activeTab.value === 'steam') return apps.value.filter(a => a.category === 'Steam')
  if (activeTab.value === 'epic') return apps.value.filter(a => a.category === 'Epic')
  return apps.value
})

const filtered = computed(() => {
  const q = search.value.toLowerCase().trim()
  if (!q) return tabApps.value
  return tabApps.value.filter(a =>
    a.name.toLowerCase().includes(q) ||
    (a.publisher?.toLowerCase().includes(q) ?? false)
  )
})

async function loadApps() {
  loading.value = true
  error.value = null
  selected.value = null
  selectedIcon.value = null
  try {
    apps.value = await invoke<AppInfo[]>('get_installed_apps')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function selectApp(app: AppInfo) {
  selected.value = app
  selectedIcon.value = null
  if (app.icon_path) {
    try {
      selectedIcon.value = await invoke<string | null>('get_icon_data', { iconPath: app.icon_path })
    } catch {
      selectedIcon.value = null
    }
  }
}

async function doUninstall(quiet: boolean) {
  if (!selected.value?.uninstall_string) return
  const app = selected.value
  const label = quiet && app.quiet_uninstall_string ? 'silent ' : ''
  const ok = confirm(`Uninstall "${app.name}"?\n\nThis will run the ${label}uninstaller. The app window may appear. Leftovers can be scanned afterwards.`)
  if (!ok) return
  uninstalling.value = true
  try {
    await invoke('run_uninstall', {
      uninstallString: app.uninstall_string,
      quietUninstallString: app.quiet_uninstall_string,
      useQuiet: quiet,
    })
  } catch (e) {
    alert(`Uninstall failed: ${e}`)
  } finally {
    uninstalling.value = false
  }
}

onMounted(loadApps)
</script>

<template>
  <div class="layout">

    <!-- Top bar -->
    <header class="topbar">
      <span class="brand">SRI Uninstaller</span>
      <nav class="tabs">
        <button
          v-for="tab in ([
            { key: 'apps',   label: 'Apps',   cnt: counts.apps },
            { key: 'system', label: 'System', cnt: counts.system },
            { key: 'steam',  label: 'Steam',  cnt: counts.steam },
            { key: 'epic',   label: 'Epic',   cnt: counts.epic },
            { key: 'all',    label: 'All',    cnt: counts.all },
          ] as const)"
          :key="tab.key"
          :class="['tab', { active: activeTab === tab.key }]"
          @click="activeTab = tab.key; selected = null"
        >
          {{ tab.label }}
          <span class="tab-cnt">{{ tab.cnt }}</span>
        </button>
      </nav>
      <button class="refresh" @click="loadApps" :disabled="loading" title="Refresh">
        <svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
          <path d="M8 3a5 5 0 1 0 4.546 2.914.5.5 0 0 1 .908-.417A6 6 0 1 1 8 2v1z"/>
          <path d="M8 4.466V.534a.25.25 0 0 1 .41-.192l2.36 1.966c.12.1.12.284 0 .384L8.41 4.658A.25.25 0 0 1 8 4.466z"/>
        </svg>
      </button>
    </header>

    <!-- Body -->
    <div class="body">

      <!-- Sidebar -->
      <aside class="sidebar">
        <input v-model="search" class="search" placeholder="Search apps or publisher…" type="search" />

        <div v-if="loading" class="state">Loading installed apps…</div>
        <div v-else-if="error" class="state err">{{ error }}</div>
        <div v-else-if="filtered.length === 0" class="state">No results</div>

        <ul v-else class="list">
          <li
            v-for="app in filtered"
            :key="app.id"
            :class="['item', { active: selected?.id === app.id }]"
            @click="selectApp(app)"
          >
            <span
              class="badge"
              :style="{ background: badgeColor(app.name) }"
            >{{ app.name[0].toUpperCase() }}</span>
            <span class="item-name">{{ app.name }}</span>
            <span class="item-size">{{ formatSize(app.estimated_size_kb) }}</span>
          </li>
        </ul>
      </aside>

      <!-- Detail -->
      <main class="detail">
        <div v-if="!selected" class="empty">
          <svg width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="#333" stroke-width="1.2">
            <rect x="3" y="3" width="18" height="18" rx="2"/>
            <path d="M9 9h6M9 12h6M9 15h4"/>
          </svg>
          <p>Select an app to see details</p>
        </div>

        <div v-else class="card">
          <!-- App header -->
          <div class="card-header">
            <div class="app-icon-wrap">
              <img v-if="selectedIcon" :src="selectedIcon" class="app-icon" alt="" />
              <span v-else class="app-icon-badge" :style="{ background: badgeColor(selected.name) }">
                {{ selected.name[0].toUpperCase() }}
              </span>
            </div>
            <div class="card-title-block">
              <h2>{{ selected.name }}</h2>
              <span v-if="categoryLabel(selected.category)" class="cat-badge" :class="selected.category.toLowerCase()">
                {{ categoryLabel(selected.category) }}
              </span>
            </div>
          </div>

          <!-- Info table -->
          <table class="info-table">
            <tbody>
              <tr v-if="selected.version">
                <td class="key">Version</td>
                <td>{{ selected.version }}</td>
              </tr>
              <tr v-if="selected.publisher">
                <td class="key">Publisher</td>
                <td>{{ selected.publisher }}</td>
              </tr>
              <tr v-if="selected.install_location">
                <td class="key">Location</td>
                <td class="mono">{{ selected.install_location }}</td>
              </tr>
              <tr v-if="selected.install_date">
                <td class="key">Installed</td>
                <td>{{ selected.install_date }}</td>
              </tr>
              <tr>
                <td class="key">Size</td>
                <td>{{ formatSize(selected.estimated_size_kb) }}</td>
              </tr>
              <tr>
                <td class="key">Registry</td>
                <td>{{ sourceLabel(selected.source) }}</td>
              </tr>
              <tr v-if="selected.uninstall_string">
                <td class="key">Uninstaller</td>
                <td class="mono">{{ selected.uninstall_string }}</td>
              </tr>
            </tbody>
          </table>

          <!-- Actions -->
          <div class="actions">
            <template v-if="selected.category === 'Steam'">
              <p class="platform-note">
                Steam app — will open Steam's own uninstall dialog.
              </p>
            </template>
            <template v-else-if="selected.category === 'Epic'">
              <p class="platform-note">
                Epic Games app — will open the Epic Games Launcher uninstaller.
              </p>
            </template>

            <div class="btn-row">
              <button
                class="btn-uninstall"
                :disabled="!selected.uninstall_string || uninstalling"
                @click="doUninstall(false)"
              >
                {{ uninstalling ? 'Starting…' : 'Uninstall' }}
              </button>
              <button
                v-if="selected.quiet_uninstall_string"
                class="btn-silent"
                :disabled="uninstalling"
                @click="doUninstall(true)"
              >
                Silent Uninstall
              </button>
            </div>

            <p v-if="!selected.uninstall_string" class="no-uninstall">
              No uninstall command found in registry.
            </p>
          </div>
        </div>
      </main>

    </div>
  </div>
</template>

<style>
*, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }

:root {
  --bg:       #0d0d0d;
  --bg2:      #131313;
  --bg3:      #1a1a1a;
  --border:   #252525;
  --border2:  #2e2e2e;
  --text:     #d8d8d8;
  --text2:    #888;
  --text3:    #555;
  --accent:   #4b8fd4;
  --accent2:  #3a7abf;
  --red:      #c0392b;
  --red2:     #a93226;
}

body {
  font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
  background: var(--bg);
  color: var(--text);
  height: 100vh;
  overflow: hidden;
  font-size: 13px;
}

.layout {
  display: flex;
  flex-direction: column;
  height: 100vh;
}

/* ── Top bar ─────────────────────────────────────────── */
.topbar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 0 14px;
  height: 40px;
  background: var(--bg2);
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}

.brand {
  font-size: 12px;
  font-weight: 700;
  color: #fff;
  letter-spacing: .3px;
  margin-right: 4px;
}

.tabs {
  display: flex;
  gap: 2px;
}

.tab {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  background: none;
  border: none;
  border-radius: 4px;
  color: var(--text2);
  cursor: pointer;
  font-size: 12px;
  transition: background .15s, color .15s;
}
.tab:hover { background: var(--bg3); color: var(--text); }
.tab.active { background: var(--bg3); color: #fff; }

.tab-cnt {
  font-size: 11px;
  background: var(--border2);
  color: var(--text2);
  padding: 1px 5px;
  border-radius: 10px;
  min-width: 20px;
  text-align: center;
}
.tab.active .tab-cnt { background: #2a4a6a; color: var(--accent); }

.refresh {
  margin-left: auto;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 28px; height: 28px;
  background: none;
  border: 1px solid var(--border2);
  border-radius: 5px;
  color: var(--text2);
  cursor: pointer;
  transition: background .15s, color .15s;
}
.refresh:hover { background: var(--bg3); color: var(--text); }
.refresh:disabled { opacity: .4; cursor: not-allowed; }

/* ── Body ────────────────────────────────────────────── */
.body {
  display: flex;
  flex: 1;
  overflow: hidden;
}

/* ── Sidebar ─────────────────────────────────────────── */
.sidebar {
  width: 300px;
  min-width: 200px;
  display: flex;
  flex-direction: column;
  border-right: 1px solid var(--border);
  background: var(--bg2);
}

.search {
  margin: 8px;
  padding: 6px 10px;
  background: var(--bg3);
  border: 1px solid var(--border2);
  border-radius: 5px;
  color: var(--text);
  font-size: 12px;
  outline: none;
  flex-shrink: 0;
}
.search:focus { border-color: var(--accent2); }
.search::placeholder { color: var(--text3); }

.state { padding: 16px; color: var(--text2); font-size: 12px; }
.state.err { color: #e74c3c; }

.list {
  list-style: none;
  overflow-y: auto;
  flex: 1;
}
.list::-webkit-scrollbar { width: 5px; }
.list::-webkit-scrollbar-track { background: transparent; }
.list::-webkit-scrollbar-thumb { background: var(--border2); border-radius: 3px; }

.item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  cursor: pointer;
  border-bottom: 1px solid #161616;
}
.item:hover  { background: var(--bg3); }
.item.active { background: #172840; }

.badge {
  width: 24px; height: 24px;
  border-radius: 5px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 11px;
  font-weight: 700;
  color: rgba(255,255,255,.85);
  flex-shrink: 0;
}

.item-name {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 12px;
}

.item-size {
  font-size: 11px;
  color: var(--text3);
  flex-shrink: 0;
}

/* ── Detail ──────────────────────────────────────────── */
.detail {
  flex: 1;
  overflow-y: auto;
  padding: 24px 28px;
}
.detail::-webkit-scrollbar { width: 5px; }
.detail::-webkit-scrollbar-thumb { background: var(--border2); border-radius: 3px; }

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  margin-top: 80px;
  color: var(--text3);
  font-size: 13px;
}

.card { max-width: 680px; }

.card-header {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-bottom: 20px;
}

.app-icon-wrap { flex-shrink: 0; }

.app-icon {
  width: 40px; height: 40px;
  border-radius: 8px;
  image-rendering: pixelated;
}

.app-icon-badge {
  width: 40px; height: 40px;
  border-radius: 8px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 18px;
  font-weight: 700;
  color: rgba(255,255,255,.85);
}

.card-title-block { display: flex; flex-direction: column; gap: 4px; }

.card-title-block h2 {
  font-size: 17px;
  font-weight: 600;
  color: #fff;
  line-height: 1.2;
}

.cat-badge {
  display: inline-block;
  padding: 2px 7px;
  border-radius: 4px;
  font-size: 11px;
  font-weight: 500;
  align-self: flex-start;
}
.cat-badge.system  { background: #2a2a1a; color: #c8b400; }
.cat-badge.steam   { background: #1a2a3a; color: #5ba4cf; }
.cat-badge.epic    { background: #2a1a2a; color: #c48fcf; }

.info-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
  margin-bottom: 20px;
}
.info-table td {
  padding: 8px 10px;
  border-bottom: 1px solid var(--border);
  vertical-align: top;
  line-height: 1.4;
}
.info-table td.key {
  color: var(--text2);
  width: 90px;
  white-space: nowrap;
  font-size: 12px;
}
.info-table td.mono {
  font-family: 'Cascadia Code', 'Consolas', monospace;
  font-size: 11px;
  word-break: break-all;
  color: #aaa;
}

.actions { display: flex; flex-direction: column; gap: 8px; }

.platform-note {
  font-size: 12px;
  color: var(--text2);
  padding: 6px 10px;
  background: var(--bg3);
  border-left: 2px solid var(--border2);
  border-radius: 3px;
}

.btn-row { display: flex; gap: 8px; }

.btn-uninstall {
  padding: 7px 18px;
  background: var(--red);
  color: #fff;
  border: none;
  border-radius: 5px;
  font-size: 13px;
  cursor: pointer;
  transition: background .15s;
}
.btn-uninstall:hover:not(:disabled) { background: var(--red2); }
.btn-uninstall:disabled { background: #2a1515; color: #664; cursor: not-allowed; }

.btn-silent {
  padding: 7px 18px;
  background: var(--bg3);
  color: var(--text2);
  border: 1px solid var(--border2);
  border-radius: 5px;
  font-size: 13px;
  cursor: pointer;
  transition: background .15s, color .15s;
}
.btn-silent:hover:not(:disabled) { background: var(--border2); color: var(--text); }
.btn-silent:disabled { opacity: .4; cursor: not-allowed; }

.no-uninstall {
  font-size: 12px;
  color: var(--text3);
  font-style: italic;
}
</style>
