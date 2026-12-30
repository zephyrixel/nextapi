import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function Profiles({ user, data }: { user: string; data: Schema['Profiles'] }) {
  const { t } = useTranslation(['billing', 'ops'])
  const [id, setId] = useState('')
  const field = data.fields.find(f => f.id === id)
  const [kind, setKind] = useState('text')
  const values = new Map(data.values.filter(v => v.user_id === user).map(v => [v.field_id, v]))
  return <>
    {data.fields.length > 0 && <Command op="saveProfiles" label={t('saveValues')} action="profiles"
      key={user + data.values.map(v => v.field_id + '/' + v.revision).join(',')} invalidate={['profiles']}
      confirm={t('confirmValues', { id: user })} params={(form, header) => {
        const changes = data.fields.flatMap(({ id }) => {
          if (!id) return []
          const old = values.get(id)
          const input = String(form.get(id))
          const value = input.trim() ? input : null
          return value === (old?.value ?? null) ? [] : [{ user_id: user, field_id: id, revision: old?.revision ?? '0', value }]
        })
        return changes.length ? { header, body: { fields: [], values: changes } } : null
      }}>
      <p className="text-sm text-muted-foreground">{t('clearValue')}</p>
      {data.fields.map(({ id, name, kind }) => id && <Field key={id} label={name} control={kind === 'boolean'
        ? <select className="control" name={id} defaultValue={values.get(id)?.value ?? ''}>
            <option value="">—</option><option value="true">{t('ops:yes')}</option><option value="false">{t('ops:no')}</option>
          </select>
        : <Input name={id} defaultValue={values.get(id)?.value ?? ''} maxLength={512} pattern={kind === 'integer' ? '-?[0-9]+' : undefined} />} />)}
    </Command>}
    <Field label={t('globalField')} control={<select className="control" value={id} onChange={e => setId(e.target.value)}>
      <option value="">{t('addField')}</option>
      {data.fields.map(f => <option key={f.id} value={f.id ?? ''}>{f.name}</option>)}
    </select>} />
    <Command key={id + '/' + field?.revision} op="saveProfiles" action="profiles" invalidate={['profiles']} label={t('saveField')}
      confirm={form => t('fieldConfirm', { name: form.get('name') })}
      params={(form, header) => ({ header, body: { fields: [{
        id: field?.id ?? null, revision: field?.revision ?? '0', name: String(form.get('name')).trim(),
        kind: field?.kind ?? kind, position: Number(form.get('position')), from_display_name: form.has('from_display_name'),
      }], values: [] } })}>
      <Field label={t('fieldName')} control={<Input name="name" maxLength={64} required defaultValue={field?.name} />} />
      <Field label={t('fieldType')} control={<select className="control" value={field?.kind ?? kind} disabled={!!field} onChange={e => setKind(e.target.value)}>
        {['text', 'integer', 'boolean'].map(k => <option value={k} key={k}>{t('kind_' + k)}</option>)}
      </select>} />
      <Field label={t('position')} control={<Input name="position" type="number" required min={0} defaultValue={field?.position ?? data.fields.length} />} />
      {(field?.kind ?? kind) === 'text' && <label><input name="from_display_name" type="checkbox" defaultChecked={field?.from_display_name} /> {t('useDisplayName')}</label>}
    </Command>
  </>
}
