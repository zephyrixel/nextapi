import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { ListDetail, Clock, Command, Filters, LoadMore, PageHeader, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Dialog } from '@/shared/ui/Dialog'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function SubscriptionManagement() {
  const { t } = useTranslation('billing')
  const [filters, setFilters] = useState({ user_id: '', group_id: '' })
  const [cursor, setCursor] = useState('')
  const [grant, setGrant] = useState(false)
  const [detail, setDetail] = useState('')
  const { user_id, group_id } = filters
  const query = useResource('adminSubscriptions', { query: {
    ...user_id && { user_id }, ...group_id && { group_id }, ...cursor && { cursor },
  } })
  const current = query.data?.items.find(row => row.id === detail)
  return <>
    <PageHeader description={query.data && <Clock value={query.data.as_of} />} action={<Dialog open={grant} onOpenChange={setGrant}
      title={t('grant')} description={t('grantHint')} trigger={<Button label={t('grant')} intent="primary" />}>
      {grant && <Command op="grantSubscription" action="subscribe" label={t('grant')} invalidate={['adminSubscriptions']}
        confirm={data => t('confirmGrant') + ' · #' + data.get('user_id') + ' / #' + data.get('group_id')}
        params={(data, header) => {
          const amount = (key: string) => ({ currency: 'USD', amount: String(data.get(key)) })
          return { header, body: { user_id: String(data.get('user_id')), group_id: String(data.get('group_id')),
            days: Number(data.get('days')), timezone: String(data.get('timezone')), daily: amount('daily'),
            ...data.get('weekly') && { weekly: amount('weekly') }, ...data.get('monthly') && { monthly: amount('monthly') } } }
        }} onDone={() => { setGrant(false); setCursor('') }}>
        <Targets filters={filters} required />
        <Field label={t('days')} control={<Input type="number" name="days" required min={1} />} />
        <Field label={t('timezone')} control={<Input name="timezone" required defaultValue="UTC" />} />
        {['daily','weekly','monthly'].map(k => <Field key={k} label={t(k)} control={<Input name={k} required={k === 'daily'}
          inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" />} />)}
      </Command>}
    </Dialog>} />
    <Filters label={t('subscriptions')}><form className="grid items-end gap-3 md:grid-cols-[1fr_1fr_auto]" onSubmit={event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      setFilters({ user_id: String(form.get('user_id')), group_id: String(form.get('group_id')) })
      setCursor('')
      setDetail('')
    }}>
      <Targets filters={filters} />
      <Button type="submit" intent="secondary" label={t('apply')} />
    </form></Filters>
    <ReadState query={query} />
    {query.data && <>
      <ListDetail title={t('windows')} onClose={() => setDetail('')} list={<>
        <Records caption={t('subscriptions')} rows={query.data.items} getRowId={row => row.id} columns={[
          { header: t('user'), cell: ({ row: { original: plan } }) => <button className="min-h-row underline" type="button"
            aria-expanded={plan.id === detail} onClick={() => setDetail(plan.id)}>#{plan.user_id} · {t('windows')}</button> },
          { header: t('group'), accessorKey: 'group_id' }, { header: t('timezone'), accessorKey: 'timezone' },
          { header: t('expires'), cell: ({ row }) => <Clock value={row.original.valid_until} /> },
          { header: t('status'), accessorFn: row => t(row.revoked ? 'voucher.revoked' : Date.parse(row.valid_until) <= Date.now() ? 'voucher.expired' : 'voucher.active') },
        ]} />
        <LoadMore cursor={query.data.next_cursor} next={setCursor} back={cursor ? () => setCursor('') : undefined} />
      </>}>
        {current && <Windows key={current.revision + ':' + current.id} plan={current} />}
      </ListDetail>
    </>}
  </>
}

function Targets({ filters, required = false }: { filters: { user_id: string; group_id: string }; required?: boolean }) {
  const { t } = useTranslation('billing')
  return <>{(['group_id', 'user_id'] as const).map(key => <Field key={key} label={t(key === 'group_id' ? 'group' : 'user')}
    control={<Input name={key} defaultValue={filters[key]} required={required} inputMode="numeric" pattern="[1-9][0-9]*" />} />)}</>
}

function Windows({ plan }: { plan: Schema['Subscription'] }) {
  const { t } = useTranslation('billing')
  const money = (m: Schema['Money']) => m.amount + ' ' + m.currency
  const label = t(plan.revoked ? 'restore' : 'revoke')
  return <Section title={t('windows') + ' · #' + plan.id}>
    <Records caption={plan.timezone} rows={plan.windows} getRowId={w => w.dimension + w.from} columns={[
      { header: t('period'), accessorKey: 'dimension' }, { header: t('starts'), cell: ({ row }) => <Clock value={row.original.from} /> },
      { header: t('expires'), cell: ({ row }) => <Clock value={row.original.to} /> },
      { header: t('used'), accessorFn: w => money(w.used) }, { header: t('held'), accessorFn: w => money(w.held) },
      { header: t('ceiling'), accessorFn: w => money(w.limit) },
    ]} />
    <Command op="setSubscription" action={plan.revoked ? 'restore_subscription' : 'revoke_subscription'} label={label} danger={!plan.revoked}
      invalidate={['adminSubscriptions']} confirm={label + ' · #' + plan.id}
      params={(_, header) => ({ header, path: { id: plan.id }, body: { revision: plan.revision, revoked: !plan.revoked } })} />
  </Section>
}
