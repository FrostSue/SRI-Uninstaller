export interface AppInfo {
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

export interface LeftoverItem {
  id: number
  kind: 'folder' | 'file' | 'registry_key' | 'registry_value'
  path: string
  description: string
}

export interface AppError {
  code: 'StillInstalled' | 'Protected' | 'AccessDenied' | 'InUse' | 'NotFound' | 'Stale' | 'Other'
  message: string
}

export function toAppError(e: unknown): AppError {
  return typeof e === 'object' && e !== null && 'code' in e
    ? e as AppError
    : { code: 'Other', message: String(e) }
}

// The registry key name alone is not unique: the same id can exist in several sources.
export function uid(app: AppInfo): string {
  return `${app.source}:${app.id}`
}
