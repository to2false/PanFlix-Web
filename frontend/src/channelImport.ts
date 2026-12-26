import type { Channel } from './api'

export function channelId(input: string) {
  const id = input.trim().replace(/\/+$/, '').replace(/^(?:https:\/\/t\.me\/)?(?:s\/)?@?/, '')
  return /^[a-zA-Z0-9_]+$/.test(id) ? id.toLowerCase() : ''
}

export function previewImport(text: string, channels: Channel[]) {
  const value = text.trim()
  let rows: unknown[]
  if (value.startsWith('[')) {
    let parsed: unknown
    try {
      parsed = JSON.parse(value)
    } catch {
      return { error: 'JSON 格式有误，请检查数组和引号' }
    }
    if (!Array.isArray(parsed)) return { error: '请粘贴频道数组' }
    rows = parsed
  } else {
    rows = value.split('\n').filter((line) => line.trim()).map((id) => ({ id }))
  }

  const merged = new Map(channels.map((channel) => [channel.id, channel]))
  const invalid: number[] = []
  let duplicates = 0
  let named = 0
  rows.forEach((row, index) => {
    const id = row && typeof row === 'object' && 'id' in row && typeof row.id === 'string'
      ? channelId(row.id) : ''
    const name = row && typeof row === 'object' && 'name' in row ? row.name : ''
    if (!id || typeof name !== 'string') {
      invalid.push(index + 1)
      return
    }
    const existing = merged.get(id)
    if (!existing) {
      merged.set(id, { id, name: name.trim(), enabled: true })
      return
    }
    duplicates++
    if (!existing.name && name.trim()) {
      merged.set(id, { ...existing, name: name.trim() })
      named++
    }
  })
  return { channels: [...merged.values()], added: merged.size - channels.length, named, duplicates, invalid }
}
