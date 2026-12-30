import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command, ReadState, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

function time(minutes: number) {
  return [Math.floor(minutes / 60), minutes % 60].map(n => String(n).padStart(2, '0')).join(':')
}

function minutes(time: string) {
  return Number(time.slice(0, 2)) * 60 + Number(time.slice(3))
}

export default function Tariff({ id }: { id: string }) {
  const { t } = useTranslation('pricing')
  const query = useResource('getTariff', { path: { id } })
  return <Section title={t('tariff')}>
    <ReadState query={query} />
    {query.data && <Editor key={id + '/' + query.data.revision} id={id} tariff={query.data} />}
  </Section>
}

function Editor({ id, tariff }: { id: string; tariff: Schema['Tariff'] }) {
  const { t } = useTranslation('pricing')
  const [rows, setRows] = useState(() => tariff.periods.map((period, index) => ({ period, key: String(index) })))
  return <Command op="saveTariff" label={t('saveTariff')} action="tariff" invalidate={['getTariff']}
    confirm={t('confirmTariff', { id, count: rows.length })}
    params={(f, header) => {
      const periods = rows.map(({ key }) => {
        const value = (field: string) => String(f.get(key + field)).trim()
        return { layer: value('layer'), zone: value('zone'), weekdays: f.has(key + 'weekdays'),
          start_minute: minutes(value('start')), end_minute: minutes(value('end')), factor: value('factor') }
      })
      if (!f.has('usage_only') && !f.has('enforce_grant_window')) return null
      return { header, path: { id }, body: { revision: tariff.revision, usage_only: f.has('usage_only'),
        enforce_grant_window: f.has('enforce_grant_window'), periods } }
    }}>
    <p className="text-sm text-muted-foreground">{t('periodHint')}</p>
    <label><input type="checkbox" name="usage_only" defaultChecked={tariff.usage_only} /> {t('usageOnly')}</label>
    <label><input type="checkbox" name="enforce_grant_window" defaultChecked={tariff.enforce_grant_window} /> {t('enforce')}</label>
    {rows.map(({ period, key }, index) => <fieldset key={key} className="grid gap-3 border-t py-2 sm:grid-cols-2 lg:grid-cols-3">
      <legend>{t('periods')} {index + 1}</legend>
      <Field label={t('layer')} control={<select name={key + 'layer'} className="control" defaultValue={period.layer}>
        <option value="group">{t('group')}</option><option value="channel">{t('channelLayer')}</option>
      </select>} />
      <Field label={t('zone')} control={<Input name={key + 'zone'} defaultValue={period.zone} required />} />
      <Field label={t('factor')} control={<Input name={key + 'factor'} inputMode="decimal" defaultValue={period.factor} pattern="[0-9]+([.][0-9]{1,8})?" required />} />
      <Field label={t('start')} control={<Input name={key + 'start'} type="time" defaultValue={time(period.start_minute)} required />} />
      <Field label={t('end')} control={<Input name={key + 'end'} pattern="([01][0-9]|2[0-3]):[0-5][0-9]|24:00" defaultValue={time(period.end_minute)} required />} />
      <label className="self-center"><input type="checkbox" name={key + 'weekdays'} defaultChecked={period.weekdays} /> {t('weekdays')}</label>
      <Button label={t('remove')} intent="secondary" onClick={() => setRows(rows.filter(row => row.key !== key))} />
    </fieldset>)}
    <Button label={t('addPeriod')} intent="secondary" disabled={rows.length >= 48} onClick={() => setRows([...rows, {
      key: crypto.randomUUID(), period: { layer: 'group', zone: 'UTC', start_minute: 0, end_minute: 1440, weekdays: false, factor: '1' },
    }])} />
  </Command>
}
