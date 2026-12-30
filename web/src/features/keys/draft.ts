import type { Schema } from '@/api/http'

type Key = Schema['KeyView']

export function expiry(value: Key['expires_at']) {
  return value ? new Date(value).toISOString().slice(0, 19) : ''
}

export function draft(data: FormData): Schema['KeyCreate'] {
  const quota = String(data.get('quota')).trim()
  const expires = String(data.get('expires_at'))
  return {
    label: String(data.get('label')).trim(),
    group_ids: [String(data.get('group_ids'))],
    address_policy: String(data.get('address_policy')).split(/[\s,]+/).filter(Boolean),
    quota: quota ? { amount: quota, currency: 'USD' } : null,
    expires_at: expires ? new Date(expires + 'Z').toISOString() : null,
  }
}

// Compare against the version the user edited. A concurrent change to an
// untouched field must not be copied back from the draft.
export function changes(original: Key, next: Schema['KeyCreate']) {
  const patch: Schema['KeyPatch'] = {}
  if (next.label !== original.label) patch.label = next.label
  if (next.group_ids[0] !== original.group_ids[0]) patch.group_ids = next.group_ids
  if (next.address_policy.join('\n') !== original.address_policy.join('\n')) patch.address_policy = next.address_policy
  if (next.quota?.amount !== original.quota?.amount) {
    patch.quota = next.quota ? { mode: 'set', value: next.quota } : { mode: 'clear' }
  }
  if (expiry(next.expires_at) !== expiry(original.expires_at)) {
    patch.expires_at = next.expires_at ? { mode: 'set', value: next.expires_at } : { mode: 'clear' }
  }
  return patch
}
