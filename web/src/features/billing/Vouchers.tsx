import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { endpoints } from '@/api/generated/endpoints'
import type { Schema } from '@/api/http'
import { Choices, Clock, Command, LoadMore, Metric, PageHeader, ReadState, Records, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Delivery, Issue } from './Issue'

const Promotions = lazy(() => import('./Promotions'))

export function Vouchers() {
  const { t } = useTranslation('billing')
  const [tab, setTab] = useState('vouchers')
  const [issuing, setIssuing] = useState(false)
  const [delivery, setDelivery] = useState<Schema['Voucher']>()
  return <>
    <PageHeader action={tab === 'vouchers' && <Dialog title={t('issue')} description={t('issueHint')} open={issuing}
      onOpenChange={setIssuing} trigger={<Button label={t('issue')} intent="primary" />}>
      {issuing && <Issue done={value => { setIssuing(false); setDelivery(value) }} />}
    </Dialog>} />
    {delivery && <Delivery value={delivery} close={() => setDelivery(undefined)} />}
    <Choices value={tab} onChange={setTab} label={t('vouchers')} options={[['vouchers', t('vouchers')], ['promotions', t('promotions')]]} />
    {tab === 'vouchers' ? <Directory /> : <Suspense fallback={t('app:loading')}><Promotions /></Suspense>}
  </>
}

function Directory() {
  const { t } = useTranslation('billing')
  const [cursor, setCursor] = useState('')
  const [selected, setSelected] = useState<string[]>([])
  const [expire, setExpire] = useState(false)
  const counts = useResource('voucherCounts', {})
  const list = useResource('listVouchers', { query: cursor ? { cursor } : {} })
  const active = list.data?.items.filter(v => v.state === 'active' && selected.includes(v.id)) ?? []
  const page = (key: string) => { setCursor(key); setSelected([]) }
  return <>
    <a className="inline-flex min-h-touch items-center underline" download href={endpoints.exportVouchers.path}>
      {t('downloadRecords')} ↓
    </a>
    <ReadState query={counts} />
    {counts.data && <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
      {(['total','used','expired','revoked'] as const).map(k => <Metric key={k} label={t(k)}>{counts.data?.[k]}</Metric>)}
    </div>}
    <ReadState query={list} />
    {list.data && <>
      {active.length > 0 && <Command key={active.map(v => v.id).join()} op="editVouchers" action="edit_vouchers" label={t('batch')} danger
        invalidate={['listVouchers', 'voucherCounts']} confirm={data => t(expire ? 'expire' : 'revoke') + ' · ' + active.map(v => v.id).join(', ') + ' ' + (data.get('expires_at') ?? '')}
        params={(data, header) => {
          const ids = active.map(v => v.id)
          const body: Schema['VoucherBatch'] = expire
            ? { action: 'expire', ids, expires_at: new Date(String(data.get('expires_at'))).toISOString() }
            : { action: 'revoke', ids }
          return { header, body }
        }} onDone={() => setSelected([])}>
        <Field label={t('batch')} control={<select className="control" value={expire ? 'expire' : 'revoke'} onChange={e => setExpire(e.target.value === 'expire')}>
          <option value="revoke">{t('revoke')}</option><option value="expire">{t('expire')}</option>
        </select>} />
        {expire && <Field label={t('expires')} control={<Input type="datetime-local" required name="expires_at" />} />}
      </Command>}
      <Records rows={list.data.items} caption={t('vouchers')} getRowId={v => v.id} columns={[
        { header: 'ID', cell: ({ row: { original: v } }) => <label className="flex min-h-touch items-center gap-2">
          {v.state === 'active' && <input type="checkbox" checked={selected.includes(v.id)} aria-label={t('app:selectRow', { id: v.id })}
            onChange={e => setSelected(e.target.checked ? [...selected, v.id] : selected.filter(id => id !== v.id))} />}#{v.id}</label> },
        { header: t('status'), accessorFn: v => t('voucher.' + v.state, { defaultValue: v.state }) },
        { header: t('value'), accessorFn: v => v.concurrency ? t('concurrency') + ' ' + v.concurrency : v.amount },
        { header: t('benefit'), accessorFn: v => v.days ? '#' + v.group_id + ' · ' + v.days + ' ' + t('days') : v.registration_only ? t('registration') : v.beneficiary ?? '—' },
        { header: t('redeemedBy'), accessorFn: v => v.redeemed_by ?? '—' },
        { header: t('expires'), cell: ({ row }) => <Clock value={row.original.expires_at} /> },
        { header: t('action'), cell: ({ row: { original: v } }) => v.state === 'active' && <Command op="revokeVoucher" action="revoke_voucher"
          danger label={t('revoke')} confirm={t('confirmRevoke') + ' #' + v.id} params={(_, header) => ({ header, path: { id: v.id } })}
          invalidate={['listVouchers','voucherCounts']} /> },
      ]} />
      <LoadMore cursor={list.data.next_cursor} next={page} back={cursor ? () => page('') : undefined} />
    </>}
  </>
}
