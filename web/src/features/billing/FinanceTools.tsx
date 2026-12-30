import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Command, LoadMore, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export default function FinanceTools({ tab }: { tab: string }) {
  const { t } = useTranslation('billing')
  return <Section title={t(tab)}>
    {tab === 'affiliates' && <Affiliates />}
    {tab === 'limits' && <Command op="createLimit" action="create_limit" label={t('limits')}
      confirm={f => [f.get('scope_kind'), f.get('scope_id'), f.get('period'), f.get('ceiling'), 'USD'].join(' · ')}
      params={(f, header) => ({ header, body: { scope_id: String(f.get('scope_id')), scope_kind: String(f.get('scope_kind')),
        period: String(f.get('period')), ceiling: { amount: String(f.get('ceiling')), currency: 'USD' } } })}>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t('scope')} control={<select name="scope_kind" className="control">
          {['invocation', 'account', 'platform'].map(k => <option key={k} value={k}>{t(k)}</option>)}
        </select>} />
        <Field label={t('target')} control={<Input name="scope_id" required inputMode="numeric" pattern="[1-9][0-9]*" />} />
        <Field label={t('period')} control={<select name="period" className="control">
          {['5h', 'day', 'week'].map(k => <option key={k} value={k}>{t(k)}</option>)}
        </select>} />
        <Field label={t('ceiling') + ' · USD'} control={<Input name="ceiling" required inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" />} />
      </div>
    </Command>}
    {tab === 'archive' && <Command op="archiveOperations" action="archive" danger label={t('archive')}
      confirm={f => t('archiveConfirm', { date: f.get('until') })}
      params={(f, header) => ({ header, query: { until: new Date(String(f.get('until'))).toISOString() } })}>
      <Field label={t('to')} control={<Input name="until" type="datetime-local" required />} />
    </Command>}
  </Section>
}

function Affiliates() {
  const { t } = useTranslation(['billing','ops'])
  const [cursor, setCursor] = useState('')
  const [search, setSearch] = useState('')
  const rows = useResource('affiliates', { query: { ...cursor && { cursor }, ...search && { search } } })
  return <>
    <form className="flex flex-wrap items-end gap-2" onSubmit={e => {
      e.preventDefault()
      setSearch(String(new FormData(e.currentTarget).get('search')).trim())
      setCursor('')
    }}>
      <Field label={t('search')} control={<Input type="search" name="search" />} />
      <Button type="submit" label={t('apply')} intent="secondary" />
    </form>
    <ReadState query={rows} />
    {rows.data && <>
      <Records caption={t('affiliates')} rows={rows.data} getRowId={row => row.user_id} columns={[
        { header: t('name'), accessorFn: a => a.name + ' #' + a.user_id }, { header: t('invited'), accessorKey: 'invited' },
        { header: t('rate'), accessorKey: 'basis_points' }, { header: t('earnings'), accessorKey: 'earnings' },
        { header: t('held'), accessorKey: 'frozen' }, { header: t('available'), accessorKey: 'available' },
      ]} />
      <LoadMore cursor={rows.data.length === 50 ? rows.data.at(-1)?.user_id : undefined} next={setCursor} back={cursor ? () => setCursor('') : undefined} />
    </>}
    <p>{t('ops:blocked')}</p>
  </>
}
