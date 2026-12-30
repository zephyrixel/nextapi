import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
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
  const [id, setId] = useState('')
  const [cursor, setCursor] = useState('')
  const [search, setSearch] = useState('')
  const rows = useResource('affiliates', { query: { ...cursor && { cursor }, ...search && { search } } })
  const selected = rows.data?.find(row => row.user_id === id)
  return <>
    <form className="flex flex-wrap items-end gap-2" onSubmit={e => {
      e.preventDefault()
      setSearch(String(new FormData(e.currentTarget).get('search')).trim())
      setCursor('')
      setId('')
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
        { header: t('action'), cell: ({ row }) => <Button label={t('editAffiliate')} intent="secondary" onClick={() => setId(row.id)} /> },
      ]} />
      <LoadMore cursor={rows.data.length === 50 ? rows.data.at(-1)?.user_id : undefined} next={setCursor} back={cursor ? () => setCursor('') : undefined} />
    </>}
    {selected && <AffiliateEditor key={id + '/' + selected.revision} row={selected} />}
  </>
}

function AffiliateEditor({ row }: { row: Schema['Affiliate'] }) {
  const { t } = useTranslation('billing')
  const owner = row.name + ' #' + row.user_id
  return <Section title={owner}>
    <Command op="setAffiliates" action="affiliates" label={t('saveRule')} invalidate={['affiliates']}
      confirm={f => [owner, t('rate'), f.get('basis_points'), t('freezeHours'), f.get('freeze_hours')].join(' · ')}
      params={(f, header) => ({ header, body: { reason: String(f.get('reason')).trim(), rules: [{
        user_id: row.user_id, revision: row.revision, code: String(f.get('code')).trim() || null,
        basis_points: Number(f.get('basis_points')), freeze_hours: Number(f.get('freeze_hours')),
      }] } })}>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t('referralCode')} control={<Input name="code" pattern="[a-zA-Z0-9_\-]{4,32}" defaultValue={row.code ?? ''} />} />
        <Field label={t('rate')} control={<Input name="basis_points" type="number" min={0} max={10000} defaultValue={row.basis_points} required />} />
        <Field label={t('freezeHours')} control={<Input name="freeze_hours" type="number" min={0} max={8760} defaultValue={row.freeze_hours} required />} />
        <Field label={t('reason')} control={<Input name="reason" maxLength={128} required />} />
      </div>
    </Command>
    {Number(row.available) > 0 && <Command op="recordPayout" action="payout" danger label={t('recordPayout')} invalidate={['affiliates']}
      confirm={f => t('confirmPayout', { owner, amount: f.get('amount') })}
      params={(f, header) => ({ header, body: { user_id: row.user_id, confirmed: true, receipt: String(f.get('receipt')).trim(),
        amount: { amount: String(f.get('amount')), currency: 'USD' } } })}>
      <Field label={t('amount') + ' · USD'} hint={t('available') + ' · ' + row.available}
        control={<Input name="amount" inputMode="decimal" pattern="(?=.*[1-9])[0-9]+([.][0-9]{1,8})?" required />} />
      <Field label={t('receipt')} control={<Input name="receipt" autoComplete="off" maxLength={128} required />} />
    </Command>}
  </Section>
}
