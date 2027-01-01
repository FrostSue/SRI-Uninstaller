import { computed, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { toAppError, type AppError, type AppInfo, type LeftoverItem } from '../backend'
import type { Ask } from './useDialog'

/**
 * started: the uninstaller was launched, nothing is proven yet.
 * removed: the backend confirmed that the Uninstall key is gone.
 * scanned: the leftovers belong to the latest scan.
 */
type State = 'started' | 'checking' | 'removed' | 'scanning' | 'scanned'

interface Notice {
  text: string
  error: boolean
}

/** One program from the start of its uninstaller to the end of its cleanup. */
export function useUninstallSession(
  ask: Ask,
  onRemoved: (app: AppInfo) => void,
  onInstalledAgain: () => void,
) {
  const app = ref<AppInfo | null>(null)
  const state = ref<State>('started')
  const starting = ref(false)
  const deleting = ref(false)
  const elevated = ref(false)
  const notice = ref<Notice | null>(null)
  const leftovers = ref<LeftoverItem[]>([])
  const foundNothing = ref(false)
  const selected = ref<Set<number>>(new Set())
  const failures = ref<Map<number, AppError>>(new Map())

  const busy = computed(() =>
    starting.value || deleting.value || state.value === 'checking' || state.value === 'scanning')
  const confirmedRemoved = computed(() =>
    state.value !== 'started' && state.value !== 'checking')
  /** The cleanup that is lost when SRI restarts or another uninstaller starts. */
  const unfinished = computed(() =>
    app.value && (state.value === 'removed' || leftovers.value.length > 0) ? app.value.name : null)

  invoke<boolean>('is_elevated').then(value => { elevated.value = value }, () => {})

  function clearResults() {
    leftovers.value = []
    foundNothing.value = false
    selected.value = new Set()
    failures.value = new Map()
  }

  function reset(next: AppInfo | null) {
    app.value = next
    state.value = 'started'
    notice.value = null
    clearResults()
  }

  function fail(text: string) {
    notice.value = { text, error: true }
  }

  function backToStarted(name: string) {
    state.value = 'started'
    clearResults()
    fail(`${name} is still installed. Finish its uninstaller, then check again.`)
  }

  async function start(target: AppInfo, quiet: boolean): Promise<boolean> {
    starting.value = true
    try {
      await invoke('run_uninstall', { source: target.source, id: target.id, useQuiet: quiet })
      reset({ ...target })
      return true
    } catch (e) {
      const error = toAppError(e)
      if (error.code === 'AccessDenied' && !elevated.value) {
        void offerRestart(target.name)
      } else {
        void ask({ title: 'Uninstall failed', message: error.message, notice: true })
      }
      return false
    } finally {
      starting.value = false
    }
  }

  async function offerRestart(name: string) {
    let message = `Windows did not start the uninstaller of ${name}, because it needs administrator rights.\n\nRestart SRI as administrator, then uninstall ${name} again.`
    if (unfinished.value) {
      message += `\n\nThe unfinished cleanup of ${unfinished.value} will be lost, and you cannot get it back.`
    }
    const ok = await ask({
      title: 'Administrator rights needed',
      message,
      confirmLabel: 'Restart as administrator',
      danger: !!unfinished.value,
    })
    if (!ok) return
    try {
      await invoke('restart_as_admin')
    } catch (e) {
      void ask({ title: 'SRI was not restarted', message: toAppError(e).message, notice: true })
    }
  }

  async function check() {
    const current = app.value
    if (!current || busy.value) return
    state.value = 'checking'
    notice.value = null
    try {
      await invoke('check_removed', { source: current.source, id: current.id })
      state.value = 'removed'
      onRemoved(current)
    } catch (e) {
      const error = toAppError(e)
      if (error.code === 'StillInstalled') {
        backToStarted(current.name)
      } else {
        state.value = 'started'
        fail(`Could not check whether ${current.name} is removed: ${error.message}`)
      }
    }
  }

  async function scan() {
    const current = app.value
    if (!current || busy.value || !confirmedRemoved.value) return
    state.value = 'scanning'
    notice.value = null
    clearResults()
    try {
      leftovers.value = await invoke<LeftoverItem[]>('scan_leftovers', { source: current.source, id: current.id })
      foundNothing.value = leftovers.value.length === 0
      state.value = 'scanned'
    } catch (e) {
      const error = toAppError(e)
      if (error.code === 'StillInstalled') {
        backToStarted(current.name)
        onInstalledAgain()
      } else {
        state.value = 'removed'
        fail(`The scan failed: ${error.message}`)
      }
    }
  }

  function toggle(id: number) {
    if (!selected.value.delete(id)) selected.value.add(id)
  }

  function toggleAll() {
    const all = selected.value.size === leftovers.value.length
    selected.value = new Set(all ? [] : leftovers.value.map(item => item.id))
  }

  function needsAdmin(item: LeftoverItem): boolean {
    return !elevated.value &&
      (failures.value.get(item.id)?.code === 'AccessDenied' || item.path.startsWith('HKEY_LOCAL_MACHINE\\'))
  }

  function failureText(item: LeftoverItem): string | null {
    const error = failures.value.get(item.id)
    if (!error) return null
    const partly = item.kind === 'folder' ? ' Part of the folder may already be deleted.' : ''
    if (error.code === 'AccessDenied') return `Windows denied access.${partly}`
    if (error.code === 'InUse') return `In use by another program.${partly}`
    if (error.code === 'Other') return `${error.message}${partly}`
    return error.message
  }

  async function remove(items: LeftoverItem[]) {
    const current = app.value
    if (!current || busy.value || items.length === 0) return
    const ok = await ask({
      title: items.length === 1 ? 'Delete this item permanently?' : `Delete these ${items.length} items permanently?`,
      message: 'This cannot be undone. Nothing goes to the Recycle Bin. Folders and registry keys are deleted with everything inside them.',
      paths: items.map(item => item.path),
      confirmLabel: 'Delete permanently',
      danger: true,
    })
    if (!ok || busy.value) return

    deleting.value = true
    notice.value = null
    let deleted = 0
    let stopped: AppError | null = null
    for (const item of items) {
      try {
        await invoke('delete_leftover', { itemId: item.id })
        deleted++
        leftovers.value = leftovers.value.filter(l => l.id !== item.id)
        selected.value.delete(item.id)
        failures.value.delete(item.id)
      } catch (e) {
        const error = toAppError(e)
        // These two are about the whole list, so every other item would fail the same way.
        if (error.code === 'StillInstalled' || error.code === 'Stale') {
          stopped = error
          break
        }
        failures.value.set(item.id, error)
      }
    }
    deleting.value = false
    summarize(current, items.length, deleted, stopped)
  }

  function summarize(current: AppInfo, total: number, deleted: number, stopped: AppError | null) {
    const count = `Deleted ${deleted} of ${total} ${total === 1 ? 'item' : 'items'}.`
    if (stopped) {
      clearResults()
      const installed = stopped.code === 'StillInstalled'
      state.value = installed ? 'started' : 'removed'
      fail(`${count} Stopped: ${installed ? `${current.name} is installed again.` : `${stopped.message}.`}`)
      if (installed) onInstalledAgain()
    } else if (deleted < total) {
      fail(`${count} The reason is shown on each remaining item.`)
    } else {
      notice.value = { text: count, error: false }
    }
  }

  async function restartAsAdmin() {
    const current = app.value
    if (!current || busy.value) return
    const ok = await ask({
      title: 'Restart as administrator?',
      message: `This leftover list will be lost. ${current.name} is already removed, so SRI cannot find these items again after the restart.\n\nCopy the paths first if you want to delete them by hand:`,
      paths: leftovers.value.map(item => item.path),
      confirmLabel: 'Restart and lose the list',
      danger: true,
    })
    if (!ok) return
    try {
      await invoke('restart_as_admin')
    } catch (e) {
      fail(`SRI was not restarted: ${toAppError(e).message}`)
    }
  }

  return {
    app, state, starting, deleting, busy, confirmedRemoved, unfinished, notice,
    leftovers, foundNothing, selected,
    start, check, scan, toggle, toggleAll, remove, restartAsAdmin,
    needsAdmin, failureText,
    dismiss: () => reset(null),
  }
}

export type UninstallSession = ReturnType<typeof useUninstallSession>
