<script setup lang="ts">
import { ref, onMounted, computed, reactive } from 'vue'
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

interface LeftoverItem {
  kind: string
  path: string
  reg_root: string
  reg_subkey: string
  description: string
}

const apps = ref<AppInfo[]>([])
const loading = ref(false)
const error = ref<string | null>(null)
const search = ref('')
const selected = ref<AppInfo | null>(null)
const selectedIcon = ref<string | null>(null)
const activeTab = ref<'apps' | 'system' | 'all'>('apps')
const uninstalling = ref(false)
const sortBy  = ref<'name' | 'size'>('name')
const sortDir = ref<'asc' | 'desc'>('asc')

// Icon cache: undefined = not loaded, null = loaded but no icon, string = icon data URL
const iconCache = reactive<Record<string, string | null>>({})

// Custom modal state
const modal = ref<{
  title: string
  message: string
  confirmLabel: string
  danger: boolean
  resolve: ((ok: boolean) => void) | null
} | null>(null)

function showConfirm(title: string, message: string, confirmLabel = 'OK', danger = false): Promise<boolean> {
  return new Promise(resolve => {
    modal.value = { title, message, confirmLabel, danger, resolve }
  })
}
function modalAnswer(ok: boolean) {
  modal.value?.resolve?.(ok)
  modal.value = null
}

// Leftover scanner state
const uninstalledApp = ref<AppInfo | null>(null)
const leftovers = ref<LeftoverItem[]>([])
const leftoverState = ref<'idle' | 'scanning' | 'done'>('idle')
const deletingPaths = ref<string[]>([])
const selectedLeftovers = ref<Set<string>>(new Set())

// Snapshot state
interface SnapshotStatus { taken: boolean; reg_count: number; fs_count: number }
const snapshot = ref<SnapshotStatus | null>(null)
const takingSnapshot = ref(false)
const diffingSnapshot = ref(false)

// ── Lazy-load icon directive ─────────────────────────────────────────────────
const vVisible = {
  mounted(el: any, binding: any) {
    el._iconObs = new IntersectionObserver(([entry]: IntersectionObserverEntry[]) => {
      if (entry.isIntersecting) {
        binding.value()
        el._iconObs?.disconnect()
      }
    })
    el._iconObs.observe(el)
  },
  unmounted(el: any) {
    el._iconObs?.disconnect()
  },
}

// ── Helpers ──────────────────────────────────────────────────────────────────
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

// ── Computed ─────────────────────────────────────────────────────────────────
const counts = computed(() => ({
  apps:   apps.value.filter(a => a.category !== 'System').length,
  system: apps.value.filter(a => a.category === 'System').length,
  all:    apps.value.length,
}))

const tabApps = computed(() => {
  if (activeTab.value === 'all')    return apps.value
  if (activeTab.value === 'system') return apps.value.filter(a => a.category === 'System')
  return apps.value.filter(a => a.category !== 'System')
})

const filtered = computed(() => {
  const q = search.value.toLowerCase().trim()
  let list = q
    ? tabApps.value.filter(a =>
        a.name.toLowerCase().includes(q) ||
        (a.publisher?.toLowerCase().includes(q) ?? false)
      )
    : tabApps.value
  return [...list].sort((a, b) => {
    if (sortBy.value === 'size') {
      const sa = a.estimated_size_kb ?? 0
      const sb = b.estimated_size_kb ?? 0
      return sortDir.value === 'asc' ? sa - sb : sb - sa
    }
    const na = a.name.toLowerCase()
    const nb = b.name.toLowerCase()
    return sortDir.value === 'asc' ? na.localeCompare(nb) : nb.localeCompare(na)
  })
})

function toggleSort(by: 'name' | 'size') {
  if (sortBy.value === by) {
    sortDir.value = sortDir.value === 'asc' ? 'desc' : 'asc'
  } else {
    sortBy.value = by
    sortDir.value = by === 'size' ? 'desc' : 'asc'
  }
}

// ── Actions ──────────────────────────────────────────────────────────────────
async function loadApps() {
  loading.value = true
  error.value = null
  selected.value = null
  selectedIcon.value = null
  uninstalledApp.value = null
  leftovers.value = []
  leftoverState.value = 'idle'
  snapshot.value = null
  Object.keys(iconCache).forEach(k => delete iconCache[k])
  try {
    apps.value = await invoke<AppInfo[]>('get_installed_apps')
  } catch (e) {
    error.value = String(e)
  } finally {
    loading.value = false
  }
}

async function maybeLoadIcon(app: AppInfo) {
  if (app.id in iconCache) return
  iconCache[app.id] = null
  if (!app.icon_path) return
  try {
    const icon = await invoke<string | null>('get_icon_data', { iconPath: app.icon_path })
    iconCache[app.id] = icon
    if (selected.value?.id === app.id) selectedIcon.value = icon
  } catch { /* keep null */ }
}

async function selectApp(app: AppInfo) {
  snapshot.value = null
  selected.value = app
  if (app.id in iconCache) {
    selectedIcon.value = iconCache[app.id]
    return
  }
  selectedIcon.value = null
  if (!app.icon_path) { iconCache[app.id] = null; return }
  try {
    const icon = await invoke<string | null>('get_icon_data', { iconPath: app.icon_path })
    iconCache[app.id] = icon
    if (selected.value?.id === app.id) selectedIcon.value = icon
  } catch {
    iconCache[app.id] = null
  }
}

async function doUninstall(quiet: boolean) {
  if (!selected.value?.uninstall_string) return
  const app = selected.value
  const label = quiet && app.quiet_uninstall_string ? 'Silent uninstall' : 'Uninstall'
  const platformNote = app.category === 'Steam'
    ? ' Steam will open its own uninstall dialog.'
    : app.category === 'Epic'
    ? ' Epic Games Launcher will open its own uninstall dialog.'
    : ''
  const note = quiet && app.quiet_uninstall_string
    ? 'The uninstaller will run silently in the background.'
    : `The uninstaller window may appear.${platformNote}`
  const ok = await showConfirm(
    `${label} "${app.name}"?`,
    note,
    label,
    true,
  )
  if (!ok) return
  uninstalling.value = true
  try {
    await invoke('run_uninstall', {
      uninstallString: app.uninstall_string,
      quietUninstallString: app.quiet_uninstall_string,
      useQuiet: quiet,
    })
    uninstalledApp.value = { ...app }
    apps.value = apps.value.filter(a => a.id !== app.id)
    selected.value = null
    selectedIcon.value = null
    leftoverState.value = 'idle'
    leftovers.value = []
  } catch (e) {
    await showConfirm('Uninstall Failed', String(e), 'OK', false)
  } finally {
    uninstalling.value = false
  }
}

async function scanLeftovers() {
  if (!uninstalledApp.value) return
  leftoverState.value = 'scanning'
  try {
    leftovers.value = await invoke<LeftoverItem[]>('scan_leftovers', {
      appId: uninstalledApp.value.id,
      appName: uninstalledApp.value.name,
      installLocation: uninstalledApp.value.install_location,
      publisher: uninstalledApp.value.publisher,
    })
  } catch (e) { console.error(e) }
  leftoverState.value = 'done'
}

async function deleteLeftover(item: LeftoverItem) {
  deletingPaths.value = [...deletingPaths.value, item.path]
  try {
    await invoke('delete_leftover', {
      kind: item.kind,
      regRoot: item.reg_root,
      regSubkey: item.reg_subkey,
      path: item.path,
    })
    leftovers.value = leftovers.value.filter(l => l.path !== item.path)
  } catch (e) {
    const msg = String(e)
    const needsAdmin = msg.includes('0x80070005') || msg.toLowerCase().includes('access') || msg.toLowerCase().includes('denied')
    if (needsAdmin) {
      const restart = await showConfirm(
        'Administrator Required',
        'Deleting HKLM registry keys requires running as Administrator.\n\nRestart the app as Administrator?',
        'Restart as Admin',
        false,
      )
      if (restart) await invoke('restart_as_admin')
    } else {
      await showConfirm('Failed to delete', msg, 'OK', false)
    }
  } finally {
    deletingPaths.value = deletingPaths.value.filter(p => p !== item.path)
  }
}

function toggleLeftover(path: string) {
  const s = new Set(selectedLeftovers.value)
  if (s.has(path)) s.delete(path); else s.add(path)
  selectedLeftovers.value = s
}

function toggleAllLeftovers() {
  if (selectedLeftovers.value.size === leftovers.value.length) {
    selectedLeftovers.value = new Set()
  } else {
    selectedLeftovers.value = new Set(leftovers.value.map(l => l.path))
  }
}

async function deleteSelected() {
  const toDelete = leftovers.value.filter(l => selectedLeftovers.value.has(l.path))
  for (const item of toDelete) {
    await deleteLeftover(item)
  }
  selectedLeftovers.value = new Set()
}

async function takeSnapshot() {
  if (!selected.value) return
  takingSnapshot.value = true
  try {
    snapshot.value = await invoke<SnapshotStatus>('take_snapshot')
  } catch (e) { console.error(e) } finally {
    takingSnapshot.value = false
  }
}

async function compareSnapshot() {
  if (!uninstalledApp.value || !snapshot.value) return
  diffingSnapshot.value = true
  try {
    const items = await invoke<LeftoverItem[]>('diff_snapshot', {
      appName: uninstalledApp.value.name,
      publisher: uninstalledApp.value.publisher,
    })
    // Merge with existing leftovers, deduplicating by path
    const existing = new Set(leftovers.value.map(l => l.path))
    for (const item of items) {
      if (!existing.has(item.path)) leftovers.value.push(item)
    }
    leftoverState.value = 'done'
  } catch (e) { console.error(e) } finally {
    diffingSnapshot.value = false
  }
}

function dismissLeftover() {
  uninstalledApp.value = null
  leftovers.value = []
  leftoverState.value = 'idle'
  selectedLeftovers.value = new Set()
  snapshot.value = null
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

        <div class="sort-bar">
          <button :class="['sort-btn', { active: sortBy === 'name' }]" @click="toggleSort('name')">
            Name <span v-if="sortBy === 'name'">{{ sortDir === 'asc' ? '↑' : '↓' }}</span>
          </button>
          <button :class="['sort-btn', { active: sortBy === 'size' }]" @click="toggleSort('size')">
            Size <span v-if="sortBy === 'size'">{{ sortDir === 'asc' ? '↑' : '↓' }}</span>
          </button>
        </div>

        <div v-if="loading" class="state">Loading installed apps…</div>
        <div v-else-if="error" class="state err">{{ error }}</div>
        <div v-else-if="filtered.length === 0" class="state">No results</div>

        <ul v-else class="list">
          <li
            v-for="app in filtered"
            :key="app.id"
            v-visible="() => maybeLoadIcon(app)"
            :class="['item', { active: selected?.id === app.id }]"
            @click="selectApp(app)"
          >
            <!-- Icon or letter badge -->
            <span class="icon-wrap">
              <img v-if="iconCache[app.id]" :src="iconCache[app.id]!" class="list-icon" alt="" />
              <span v-else class="badge" :style="{ background: badgeColor(app.name) }">
                {{ app.name[0]?.toUpperCase() }}
              </span>
            </span>
            <span class="item-name">{{ app.name }}</span>
            <!-- Platform badge -->
            <span v-if="app.category === 'Steam'" class="plat steam" title="Steam">S</span>
            <span v-else-if="app.category === 'Epic'" class="plat epic" title="Epic Games">E</span>
            <span class="item-size">{{ formatSize(app.estimated_size_kb) }}</span>
          </li>
        </ul>
      </aside>

      <!-- Detail -->
      <main class="detail">

        <!-- Leftover panel (shown after uninstall) -->
        <div v-if="uninstalledApp" class="lo-panel">
          <div class="lo-header">
            <span class="lo-ok">✓ Uninstalled: <strong>{{ uninstalledApp.name }}</strong></span>
            <div class="lo-actions">
              <button v-if="leftoverState === 'idle'" @click="scanLeftovers" class="btn-scan">
                Scan for leftovers
              </button>
              <span v-else-if="leftoverState === 'scanning'" class="lo-status">Scanning…</span>
              <span v-else-if="leftoverState === 'done' && leftovers.length === 0" class="lo-status lo-clean">
                ✓ No leftovers found
              </span>
              <button
                v-if="snapshot && !diffingSnapshot"
                class="btn-diff"
                @click="compareSnapshot"
                :title="'Compare against before-snapshot to find confirmed leftovers'"
              >Compare Snapshot</button>
              <span v-if="diffingSnapshot" class="lo-status">Diffing…</span>
            </div>
            <button @click="dismissLeftover" class="btn-dismiss" title="Dismiss">×</button>
          </div>

          <div v-if="leftoverState === 'done' && leftovers.length > 0" class="lo-results">
            <div class="lo-toolbar">
              <label class="lo-select-all">
                <input
                  type="checkbox"
                  :checked="selectedLeftovers.size === leftovers.length && leftovers.length > 0"
                  :indeterminate="selectedLeftovers.size > 0 && selectedLeftovers.size < leftovers.length"
                  @change="toggleAllLeftovers"
                />
                Select All ({{ selectedLeftovers.size }} / {{ leftovers.length }})
              </label>
              <button
                class="btn-lo-del-sel"
                :disabled="selectedLeftovers.size === 0 || deletingPaths.length > 0"
                @click="deleteSelected"
              >
                {{ deletingPaths.length > 0 ? 'Deleting…' : `Delete Selected (${selectedLeftovers.size})` }}
              </button>
            </div>
            <ul class="lo-list">
              <li v-for="item in leftovers" :key="item.path" class="lo-item" :class="{ selected: selectedLeftovers.has(item.path) }">
                <input
                  type="checkbox"
                  class="lo-check"
                  :checked="selectedLeftovers.has(item.path)"
                  :disabled="deletingPaths.includes(item.path)"
                  @change="toggleLeftover(item.path)"
                />
                <span class="lo-kind" :class="item.kind">{{ item.kind }}</span>
                <div class="lo-info">
                  <span class="lo-desc">{{ item.description }}</span>
                  <span class="lo-path">{{ item.path }}</span>
                </div>
                <button
                  class="btn-lo-del"
                  :disabled="deletingPaths.includes(item.path)"
                  @click="deleteLeftover(item)"
                >{{ deletingPaths.includes(item.path) ? '…' : 'Delete' }}</button>
              </li>
            </ul>
          </div>
        </div>

        <!-- Empty state -->
        <div v-if="!selected" class="empty" :class="{ shifted: !!uninstalledApp }">
          <svg v-if="!uninstalledApp" width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="#333" stroke-width="1.2">
            <rect x="3" y="3" width="18" height="18" rx="2"/>
            <path d="M9 9h6M9 12h6M9 15h4"/>
          </svg>
          <p v-if="!uninstalledApp">Select an app to see details</p>
        </div>

        <!-- App card -->
        <div v-if="selected" class="card" :class="{ 'with-banner': !!uninstalledApp }">
          <div class="card-header">
            <div class="app-icon-wrap">
              <img v-if="selectedIcon" :src="selectedIcon" class="app-icon" alt="" />
              <span v-else class="app-icon-badge" :style="{ background: badgeColor(selected.name) }">
                {{ selected.name[0]?.toUpperCase() }}
              </span>
            </div>
            <div class="card-title-block">
              <h2>{{ selected.name }}</h2>
              <div class="title-badges">
                <span v-if="selected.category === 'System'" class="cat-badge system">System Component</span>
                <span v-else-if="selected.category === 'Steam'" class="cat-badge steam">Steam</span>
                <span v-else-if="selected.category === 'Epic'" class="cat-badge epic">Epic Games</span>
              </div>
            </div>
          </div>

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

          <div class="actions">
            <p v-if="selected.category === 'Steam'" class="platform-note">
              Steam app — will open Steam's own uninstall dialog.
            </p>
            <p v-else-if="selected.category === 'Epic'" class="platform-note">
              Epic Games app — will open the Epic Games Launcher uninstaller.
            </p>

            <!-- Snapshot -->
            <div class="snapshot-row">
              <button
                class="btn-snapshot"
                :disabled="takingSnapshot || !!snapshot"
                @click="takeSnapshot"
                :title="snapshot ? `Snapshot ready — ${snapshot.reg_count} registry + ${snapshot.fs_count} filesystem entries` : 'Capture system state before uninstalling for precise leftover detection'"
              >
                <span v-if="takingSnapshot">Snapshotting…</span>
                <span v-else-if="snapshot">✓ Snapshot ready ({{ snapshot.reg_count }} reg, {{ snapshot.fs_count }} fs)</span>
                <span v-else>Take Snapshot</span>
              </button>
              <span class="snapshot-hint" v-if="!snapshot">
                Optional — take before uninstalling for diff-based leftover detection
              </span>
            </div>

            <div class="btn-row">
              <button
                class="btn-uninstall"
                :disabled="!selected.uninstall_string || uninstalling"
                @click="doUninstall(false)"
              >{{ uninstalling ? 'Starting…' : 'Uninstall' }}</button>
              <button
                v-if="selected.quiet_uninstall_string"
                class="btn-silent"
                :disabled="uninstalling"
                @click="doUninstall(true)"
              >Silent Uninstall</button>
            </div>

            <p v-if="!selected.uninstall_string" class="no-uninstall">
              No uninstall command found in registry.
            </p>
          </div>
        </div>

      </main>
    </div>

    <!-- Custom confirm modal -->
    <Teleport to="body">
      <div v-if="modal" class="modal-overlay" @click.self="modalAnswer(false)">
        <div class="modal-box">
          <p class="modal-title">{{ modal.title }}</p>
          <p class="modal-msg">{{ modal.message }}</p>
          <div class="modal-actions">
            <button class="modal-cancel" @click="modalAnswer(false)">Cancel</button>
            <button
              :class="['modal-confirm', modal.danger ? 'danger' : '']"
              @click="modalAnswer(true)"
            >{{ modal.confirmLabel }}</button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>

<style>
*, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }

:root {
  --bg:      #0d0d0d;
  --bg2:     #131313;
  --bg3:     #1a1a1a;
  --border:  #252525;
  --border2: #2e2e2e;
  --text:    #d8d8d8;
  --text2:   #888;
  --text3:   #555;
  --accent:  #4b8fd4;
  --accent2: #3a7abf;
  --red:     #c0392b;
  --red2:    #a93226;
  --green:   #27ae60;
}

body {
  font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
  background: var(--bg);
  color: var(--text);
  height: 100vh;
  overflow: hidden;
  font-size: 13px;
}

.layout { display: flex; flex-direction: column; height: 100vh; }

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

.brand { font-size: 12px; font-weight: 700; color: #fff; letter-spacing: .3px; margin-right: 4px; }

.tabs { display: flex; gap: 2px; }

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
.tab:hover  { background: var(--bg3); color: var(--text); }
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
  display: flex; align-items: center; justify-content: center;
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
.body { display: flex; flex: 1; overflow: hidden; }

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

.sort-bar {
  display: flex;
  gap: 2px;
  padding: 0 8px 6px;
  flex-shrink: 0;
}
.sort-btn {
  flex: 1;
  padding: 4px 0;
  background: none;
  border: 1px solid var(--border2);
  border-radius: 4px;
  color: var(--text3);
  font-size: 11px;
  cursor: pointer;
  transition: background .15s, color .15s;
}
.sort-btn:hover  { background: var(--bg3); color: var(--text2); }
.sort-btn.active { background: var(--bg3); color: var(--text); border-color: var(--accent2); }

.state { padding: 16px; color: var(--text2); font-size: 12px; }
.state.err { color: #e74c3c; }

.list { list-style: none; overflow-y: auto; flex: 1; }
.list::-webkit-scrollbar { width: 5px; }
.list::-webkit-scrollbar-track { background: transparent; }
.list::-webkit-scrollbar-thumb { background: var(--border2); border-radius: 3px; }

.item {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 6px 10px;
  cursor: pointer;
  border-bottom: 1px solid #161616;
}
.item:hover  { background: var(--bg3); }
.item.active { background: #172840; }

.icon-wrap { flex-shrink: 0; width: 24px; height: 24px; display: flex; align-items: center; justify-content: center; }

.list-icon { width: 24px; height: 24px; border-radius: 4px; object-fit: contain; }

.badge {
  width: 24px; height: 24px;
  border-radius: 5px;
  display: flex; align-items: center; justify-content: center;
  font-size: 11px; font-weight: 700;
  color: rgba(255,255,255,.85);
  flex-shrink: 0;
}

.item-name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12px; }

.plat {
  flex-shrink: 0;
  font-size: 9px;
  font-weight: 700;
  padding: 1px 4px;
  border-radius: 3px;
  letter-spacing: .3px;
}
.plat.steam { background: #1a2a3a; color: #5ba4cf; }
.plat.epic  { background: #2a1a2a; color: #c48fcf; }

.item-size { font-size: 11px; color: var(--text3); flex-shrink: 0; }

/* ── Detail ──────────────────────────────────────────── */
.detail { flex: 1; overflow-y: auto; padding: 0; display: flex; flex-direction: column; }
.detail::-webkit-scrollbar { width: 5px; }
.detail::-webkit-scrollbar-thumb { background: var(--border2); border-radius: 3px; }

/* ── Leftover panel ──────────────────────────────────── */
.lo-panel {
  background: #0e1a0e;
  border-bottom: 1px solid #1a3a1a;
  flex-shrink: 0;
}

.lo-header {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 16px;
}

.lo-ok { font-size: 12px; color: #4caf50; flex-shrink: 0; }
.lo-ok strong { color: #81c784; }

.lo-actions { display: flex; align-items: center; gap: 8px; flex: 1; }

.lo-status { font-size: 12px; color: var(--text2); }
.lo-status.lo-clean { color: #4caf50; }

.btn-scan {
  padding: 4px 12px;
  background: #1a3a1a;
  border: 1px solid #2a5a2a;
  border-radius: 4px;
  color: #81c784;
  font-size: 12px;
  cursor: pointer;
  transition: background .15s;
}
.btn-scan:hover { background: #1f451f; }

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
.btn-dismiss:hover { color: var(--text); }

.lo-results { display: flex; flex-direction: column; }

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
.lo-kind.registry { background: #2a1a0a; color: #d4a855; }
.lo-kind.folder   { background: #0a1a2a; color: #5ba4d4; }
.lo-kind.file     { background: #1a0a2a; color: #a07ad4; }

.lo-info { flex: 1; min-width: 0; }
.lo-desc { display: block; font-size: 12px; color: var(--text); }
.lo-path {
  display: block;
  font-size: 11px;
  color: var(--text3);
  font-family: 'Cascadia Code', 'Consolas', monospace;
  word-break: break-all;
  margin-top: 2px;
}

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

/* ── App card ────────────────────────────────────────── */
.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 12px;
  padding: 80px 28px 28px;
  color: var(--text3);
  font-size: 13px;
}
.empty.shifted { padding-top: 40px; }

.card { max-width: 680px; padding: 24px 28px; }
.card.with-banner { padding-top: 20px; }

.card-header { display: flex; align-items: center; gap: 14px; margin-bottom: 20px; }
.app-icon-wrap { flex-shrink: 0; }
.app-icon { width: 40px; height: 40px; border-radius: 8px; image-rendering: pixelated; }
.app-icon-badge {
  width: 40px; height: 40px;
  border-radius: 8px;
  display: flex; align-items: center; justify-content: center;
  font-size: 18px; font-weight: 700;
  color: rgba(255,255,255,.85);
}
.card-title-block { display: flex; flex-direction: column; gap: 4px; }
.card-title-block h2 { font-size: 17px; font-weight: 600; color: #fff; line-height: 1.2; }
.title-badges { display: flex; gap: 4px; flex-wrap: wrap; }

.cat-badge {
  display: inline-block;
  padding: 2px 7px;
  border-radius: 4px;
  font-size: 11px;
  font-weight: 500;
}
.cat-badge.system { background: #2a2a1a; color: #c8b400; }
.cat-badge.steam  { background: #1a2a3a; color: #5ba4cf; }
.cat-badge.epic   { background: #2a1a2a; color: #c48fcf; }

.info-table { width: 100%; border-collapse: collapse; font-size: 13px; margin-bottom: 20px; }
.info-table td {
  padding: 8px 10px;
  border-bottom: 1px solid var(--border);
  vertical-align: top;
  line-height: 1.4;
}
.info-table td.key { color: var(--text2); width: 90px; white-space: nowrap; font-size: 12px; }
.info-table td.mono { font-family: 'Cascadia Code', 'Consolas', monospace; font-size: 11px; word-break: break-all; color: #aaa; }

.actions { display: flex; flex-direction: column; gap: 8px; }

.platform-note {
  font-size: 12px;
  color: var(--text2);
  padding: 6px 10px;
  background: var(--bg3);
  border-left: 2px solid var(--border2);
  border-radius: 3px;
}

/* ── Snapshot ────────────────────────────────────────── */
.snapshot-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 10px;
  background: #0d1a0d;
  border: 1px solid #1a3a1a;
  border-radius: 5px;
}

.btn-snapshot {
  padding: 5px 14px;
  background: #0a2a0a;
  border: 1px solid #1e5a1e;
  border-radius: 4px;
  color: #6cce6c;
  font-size: 12px;
  cursor: pointer;
  white-space: nowrap;
  transition: background .15s;
}
.btn-snapshot:hover:not(:disabled) { background: #0f3a0f; }
.btn-snapshot:disabled { opacity: .7; cursor: default; }

.snapshot-hint { font-size: 11px; color: var(--text3); line-height: 1.4; }

.btn-diff {
  padding: 4px 12px;
  background: #0a1a2a;
  border: 1px solid #1a3a5a;
  border-radius: 4px;
  color: var(--accent);
  font-size: 12px;
  cursor: pointer;
  white-space: nowrap;
  transition: background .15s;
}
.btn-diff:hover { background: #0d2235; }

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

.no-uninstall { font-size: 12px; color: var(--text3); font-style: italic; }

/* ── Custom modal ─────────────────────────────────────── */
.modal-overlay {
  position: fixed; inset: 0;
  background: rgba(0,0,0,.55);
  display: flex; align-items: center; justify-content: center;
  z-index: 999;
}
.modal-box {
  background: var(--bg2);
  border: 1px solid var(--border2);
  border-radius: 8px;
  padding: 24px 28px 20px;
  min-width: 320px;
  max-width: 440px;
  display: flex; flex-direction: column; gap: 12px;
  box-shadow: 0 8px 32px rgba(0,0,0,.6);
}
.modal-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--text);
}
.modal-msg {
  font-size: 13px;
  color: var(--text2);
  line-height: 1.5;
}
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
