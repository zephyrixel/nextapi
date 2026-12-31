import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Params, Schema } from '@/api/http'
import { ListDetail, Choices, Clock, Command, Details, Filters, LoadMore, PageHeader, ReadState, Records, Section, useMember, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const Products = lazy(() => import('./Products'))

export function OrderManagement() {
  const { t } = useTranslation('billing')
  const { admin } = useMember()
  const [tab, setTab] = useState('orders')
  return <>
    <PageHeader description={t('orderHint')} />
    {admin && <Choices label={t('orders')} value={tab} onChange={setTab} options={[['orders', t('orders')], ['products', t('products')]]} />}
    {admin && tab === 'products' ? <Suspense fallback={t('app:loading')}><Products /></Suspense> : <OrderList admin={admin} />}
  </>
}

function OrderList({ admin }: { admin: boolean }) {
  const { t } = useTranslation('billing')
  const { can } = useMember()
  const [filters, setFilters] = useState<NonNullable<Params<'listAdminOrders'>['query']>>({ limit: 50 })
  const [cursor, setCursor] = useState('')
  const [detail, setDetail] = useState('')
  const [range, setRange] = useState({ from: '', to: '' })
  const [invalid, setInvalid] = useState(false)
  const orders = useResource('listAdminOrders', { query: { ...filters, ...cursor && { cursor } } })
  const current = orders.data?.items.find(o => o.id === detail)
  return <>
    <Filters label={t('orderHint')}><form className="grid items-end gap-3 sm:grid-cols-2 lg:grid-cols-5" onSubmit={e => {
      e.preventDefault()
      const data = new FormData(e.currentTarget)
      const from = String(data.get('from'))
      const to = String(data.get('to'))
      const status = String(data.get('status'))
      if (from && to && from >= to) { setInvalid(true); return }
      setInvalid(false)
      setRange({ from, to })
      setFilters({ ...from && { from: new Date(from).toISOString() }, ...to && { to: new Date(to).toISOString() },
        ...['paid', 'pending'].includes(status) && { status }, limit: Number(data.get('limit')) })
      setCursor('')
      setDetail('')
    }}>
      {(['from','to'] as const).map(key => <Field key={key} label={t(key)} control={<Input name={key} type="datetime-local" defaultValue={range[key]} />} />)}
      <Field label={t('status')} control={<select name="status" className="control" defaultValue={filters.status ?? ''}>
        <option value="">{t('all')}</option><option value="paid">{t('paid')}</option><option value="pending">{t('pending')}</option>
      </select>} />
      <Field label={t('pageSize')} control={<Input name="limit" type="number" min={1} max={100} required defaultValue={filters.limit} />} />
      <Button label={t('apply')} intent="secondary" type="submit" />
    </form></Filters>
    {invalid && <p role="alert">{t('badRange')}</p>}
    <ReadState query={orders} />
    {orders.data && <>
      <ListDetail title={t('order') + ' #' + detail} onClose={() => setDetail('')} list={<>
        <Records rows={orders.data.items} caption={t('orders')} getRowId={o => o.id} columns={[
          { header: t('order'), cell: ({ row: { original: o } }) => <button type="button" aria-expanded={detail === o.id}
            className="min-h-row font-mono underline" onClick={() => setDetail(o.id === detail ? '' : o.id)}>#{o.id}</button> },
          { header: t('product'), accessorKey: 'product_id' },
          { header: t('amount'), cell: ({ row }) => <div className="text-right tabular-nums">{tender(row.original.total)}</div> },
          { header: t('payment'), accessorFn: o => t(o.status === 'review' ? 'underReview' : o.status, { defaultValue: o.status }) },
          { header: t('fulfillment'), accessorFn: o => t('fulfill_' + o.fulfillment, { defaultValue: o.fulfillment }) },
          { header: t('created'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
        ]} />
      </>}>
        {current && <Section title={t('order') + ' #' + current.id}>
          <Details items={[[t('status'), t(current.status, { defaultValue: current.status })], [t('product'), current.product_id], [t('amount'), tender(current.total)], [t('expires'), <Clock value={current.expires_at} />]]} />
          {['paid', 'late'].includes(current.status) && can('approve_refund') && <Refunds key={current.id} order={current.id} />}
          {admin && current.status === 'paid' && current.fulfillment === 'failed' && <Command key={current.id} op="retryFulfillment" action="fulfill"
            invalidate={['listAdminOrders']} confirm={t('retryOrder') + ' · #' + current.id + ' · ' + tender(current.total)}
            label={t('retryOrder')} params={(_, header) => ({ header, path: { id: current.id } })} />}
        </Section>}
      </ListDetail>
      <LoadMore cursor={orders.data.next_cursor} next={setCursor} back={cursor ? () => setCursor('') : undefined} />
    </>}
  </>
}

function Refunds({ order }: { order: string }) {
  const { t } = useTranslation('billing')
  const [submitted, setSubmitted] = useState(false)
  const pending = useResource('pendingRefunds', { path: { id: order } })
  return <>
    <h3 className="font-semibold">{t('pendingRefunds')}</h3>
    <ReadState query={pending} />
    {submitted && <p role="status">{t('submittedRefund')}</p>}
    {pending.data?.length === 0 && !submitted && <p>{t('app:empty')}</p>}
    {pending.data?.map(r => <Command key={r.id} op="approveRefund" danger label={t('approve_refund')}
      invalidate={['pendingRefunds', 'listAdminOrders']} onDone={() => setSubmitted(true)}
      confirm={t('refundConfirm', { order, request: r.id, amount: tender(r.amount) })}
      params={(data, header) => {
        const reason = String(data.get('reason')).trim()
        return reason ? { header, body: { order_id: order, request_id: r.id, reason } } : null
      }}>
      <p>#{r.id} · {tender(r.amount)} · <bdi>{r.reason}</bdi></p>
      <Field label={t('approvalReason')} control={<Input name="reason" required maxLength={128} />} />
    </Command>)}
  </>
}

function tender({ currency, minor_units, scale }: Schema['Tender']) {
  if (!Number.isInteger(scale) || scale < 0 || scale > 255 || !/^-?\d+$/.test(minor_units)) return '—'
  const digits = minor_units.replace(/^-/, '').padStart(scale + 1, '0')
  const amount = scale ? digits.slice(0, -scale) + '.' + digits.slice(-scale) : digits
  return (minor_units.startsWith('-') ? '-' : '') + amount + ' ' + currency
}
