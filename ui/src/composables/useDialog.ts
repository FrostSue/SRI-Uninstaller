import { shallowRef } from 'vue'

export interface DialogOptions {
  title: string
  message: string
  paths?: string[]
  confirmLabel?: string
  danger?: boolean
  /** Only informs: shows a single button. */
  notice?: boolean
}

interface OpenDialog extends DialogOptions {
  key: number
  resolve: (ok: boolean) => void
}

export type Ask = (options: DialogOptions) => Promise<boolean>

export function useDialog() {
  const dialog = shallowRef<OpenDialog | null>(null)
  let lastKey = 0

  function answer(ok: boolean) {
    const open = dialog.value
    dialog.value = null
    open?.resolve(ok)
  }

  const ask: Ask = options => {
    // A replaced dialog was never confirmed.
    answer(false)
    return new Promise(resolve => {
      dialog.value = { ...options, key: ++lastKey, resolve }
    })
  }

  return { dialog, ask, answer }
}
