import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const limits = [
  ['threshold', 'threshold', 1, 10000, 5000],
  ['sample_bps', 'sampleRate', 0, 10000, 10000],
  ['recent_turns', 'recentTurns', 0, 64, 1],
  ['strikes', 'strikes', 0, 100, 0],
  ['ban_minutes', 'ban', 1, 43200, 20],
  ['session_minutes', 'sessionMinutes', 0, 1440, 0],
  ['retention_days', 'days', 1, 90, 30],
] as const

export function GuardEditor({ group, data }: { group: string; data: Schema['GuardStatus'] }) {
  const { t } = useTranslation('settings')
  const policy = data.policy
  const [name, setName] = useState(policy?.detector ?? '')
  const [keywords, setKeywords] = useState('keep')
  const scanner = data.scanners.find(item => item.name === name)
  const count = policy?.keyword_count ?? 0
  return <Command op="publishModeration" action="moderation" label={t('publishGuard')} invalidate={['moderationStatus']}
    danger={keywords === 'clear'} disabled={!!name && !scanner}
    confirm={form => [t('publishGuard'), '#' + group, t('mode_' + form.get('mode')), t('words_' + keywords)].join(' · ')}
    params={(f, header) => {
      const number = (key: string) => Number(f.get(key))
      const replace = keywords === 'replace' ? String(f.get('words')).split('\n').map(s => s.trim()).filter(Boolean)
        : keywords === 'clear' ? [] : null
      const mode = String(f.get('mode'))
      if (keywords === 'replace' && !replace?.length) return null
      if (mode !== 'off' && !name && !(replace?.length ?? count - Number(keywords === 'remove'))) return null
      return { header, body: { replace, remove: keywords === 'remove' ? number('remove') : null, policy: {
        group_id: group, revision: policy?.revision ?? '0', mode, detector: name || null, model: name ? String(f.get('model')) : null,
        threshold: number('threshold'), sample_bps: number('sample_bps'), recent_turns: number('recent_turns'),
        strikes: number('strikes'), ban_minutes: number('ban_minutes'), session_minutes: number('session_minutes'),
        retention_days: number('retention_days'), notify: f.has('notify'), scan_images: f.has('scan_images'),
        excluded: String(f.get('excluded')).split(/[\s,]+/).filter(Boolean), keyword_count: count,
      } } }
    }}>
    <p>{t('revision')} · {policy?.revision ?? '0'} · {t('keywords')} · {count}</p>
    <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
      <Field label={t('mode')} control={<select name="mode" className="control" defaultValue={policy?.mode ?? 'off'}>
        {['off', 'observe', 'block'].map(k => <option value={k} key={k}>{t('mode_' + k)}</option>)}
      </select>} />
      <Field label={t('detector')} control={<select className="control" value={name} onChange={e => setName(e.target.value)}>
        <option value="">{t('noDetector')}</option>
        {name && !scanner && <option disabled value={name}>{name}</option>}
        {data.scanners.map(s => <option key={s.name} value={s.name}>{s.name} · {s.engine}</option>)}
      </select>} />
      {scanner && <Field label={t('model')} control={<select key={name} className="control" required name="model"
        defaultValue={name === policy?.detector ? policy.model ?? '' : ''}>
        <option value="">—</option>
        {scanner.models.map(model => <option key={model}>{model}</option>)}
      </select>} />}
      {limits.map(([key, label, min, max, initial]) => <Field key={key} label={t(label)}
        control={<Input name={key} type="number" required min={min} max={max} defaultValue={policy?.[key] ?? initial} />} />)}
      <Field label={t('excludeAccounts')} control={<Input name="excluded" defaultValue={policy?.excluded.join(', ')} />} />
      <Field label={t('keywords')} control={<select className="control" value={keywords} onChange={e => setKeywords(e.target.value)}>
        {['keep', 'replace', ...count ? ['remove', 'clear'] : []].map(k => <option key={k} value={k}>{t('words_' + k)}</option>)}
      </select>} />
      {keywords === 'remove' && <Field label={t('keywordIndex')} control={<Input name="remove" type="number" min={0} max={count - 1} required />} />}
    </div>
    {keywords === 'replace' && <Field label={t('newWords')} control={<textarea name="words" className="control" rows={4} autoComplete="off" required />} />}
    {scanner?.images && <label><input type="checkbox" name="scan_images" defaultChecked={policy?.scan_images} /> {t('images')}</label>}
    <label><input type="checkbox" name="notify" defaultChecked={policy?.notify} /> {t('notify')}</label>
  </Command>
}
