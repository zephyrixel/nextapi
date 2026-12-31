import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const scopes = [
  ['batch', 'batch_group_ids'], ['read_reviews', 'review_group_ids'],
  ['read_orders', 'order_instance_ids'], ['reconcile', 'reconciliation_owner_ids'],
] as const

const extraScopes = ['approve_refund', 'affiliates', 'payout', 'profiles', 'moderation', 'purge_events', 'operations', 'analytics']

export function Permissions({ user }: { user: Schema['UserRow'] }) {
  const { t } = useTranslation('billing')
  return <Command op="setPermissions" action="delegate" label={t('replacePermissions')} danger invalidate={['searchUsers']}
    confirm={t('replaceConfirm', { name: user.display_name, id: user.id })}
    params={(data, header) => {
      const body: Schema['Delegation'] = { actions: [] }
      for (const [action, field] of scopes) {
        const ids = String(data.get(field)).trim().split(/[\s,]+/).filter(Boolean)
        if (ids.some(id => !/^[1-9]\d*$/.test(id))) return null
        if (ids.length) { body.actions.push(action); body[field] = ids }
      }
      if (data.has('approve_refund') && !body.order_instance_ids) return null
      if (data.has('review')) {
        if (!body.review_group_ids) return null
        body.actions.push('review')
      }
      const sections = data.getAll('section').map(String)
      if (sections.length) { body.actions.push('read_settings'); body.setting_sections = sections }
      if (data.has('settings')) {
        if (!sections.length) return null
        body.actions.push('settings')
      }
      for (const scope of extraScopes) if (data.has(scope)) body.actions.push(scope)
      return { header: { ...header, 'If-Match': `"${user.revision}"` }, path: { id: user.id }, body }
    }}>
    <p className="text-warning">{t('permissionHint')}</p>
    <div className="grid gap-3 md:grid-cols-2">
      {scopes.map(([, field]) => <Field key={field} label={t(field)} control={<Input name={field} />} />)}
    </div>
    <div className="flex flex-wrap gap-4">
      {['site', 'billing', 'gateway'].map(key => <label className="flex min-h-touch items-center gap-2" key={key}>
        <input type="checkbox" name="section" value={key} />{t('workspace:sections.' + key)}
      </label>)}
      {['settings', 'review', ...extraScopes].map(key => <label className="flex min-h-touch items-center gap-2" key={key}>
        <input type="checkbox" name={key} />{t(key)}
      </label>)}
    </div>
  </Command>
}
