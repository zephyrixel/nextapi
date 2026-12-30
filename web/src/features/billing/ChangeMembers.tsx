import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function ChangeMembers({ members, stale, done }: { members: Schema['UserRow'][]; stale: boolean; done: () => void }) {
  const { t } = useTranslation('billing')
  const [mode, setMode] = useState('keep')
  const targets = members.map(m => m.display_name + ' #' + m.id).join(', ')
  if (stale) return <p role="alert">{t('app:stale')}</p>
  return <Command op="changeMembers" label={t('batch')} action="change_members" invalidate={['searchUsers']} onDone={done}
    confirm={form => t('confirmBatch', { targets, groups: mode === 'set' ? form.get('groups') : t(mode),
      rpm: form.get('rpm') || '—', capacity: form.get('capacity') || '—' })}
    params={(form, header) => {
      if (!form.get('rpm') && !form.get('capacity') && mode === 'keep') return null
      const groups = mode === 'set' ? String(form.get('groups')).trim().split(/[\s,]+/) : []
      if (groups.length > 100 || groups.some(g => !/^[1-9]\d*$/.test(g))) return null
      return { header, body: { members: members.map(({ id, revision }) => ({ id, revision })),
        ...mode !== 'keep' && { groups }, ...form.get('capacity') && { capacity: Number(form.get('capacity')) },
        ...form.get('rpm') && { rpm: Number(form.get('rpm')) } } }
    }}>
    <p className="text-sm wrap-anywhere">{targets}</p>
    <div className="grid gap-3 md:grid-cols-3">
      <Field label={t('groups')} control={<select className="control" value={mode} onChange={e => setMode(e.target.value)}>
        {['keep','set','clearGroups'].map(k => <option key={k} value={k}>{t(k === 'set' ? 'replace' : k)}</option>)}
      </select>} />
      {mode === 'set' && <Field label={t('groupIds')} control={<Input name="groups" required />} />}
      <Field label={t('concurrency')} control={<Input type="number" min={0} max={10000} name="capacity" placeholder={t('keep')} />} />
      <Field label="RPM" control={<Input type="number" min={1} name="rpm" placeholder={t('keep')} />} />
    </div>
  </Command>
}
