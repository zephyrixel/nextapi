import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ListDetail, Choices, Clock, Command, Details, PageHeader, ReadState, Records, Section, useMember, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const Tools = lazy(() => import('./FinanceTools'))

export function BillingOverview() {
  const { t } = useTranslation('billing')
  const { admin } = useMember()
  const [tab, setTab] = useState('wallet')
  return <>
    <PageHeader description={t('financeHint')} />
    <Choices label={t('finance')} value={tab} onChange={setTab} options={[
      ['wallet', t('reconciliation')], ['window', t('windowChecks')],
      ...admin ? [['limits', t('limits')], ['affiliates', t('affiliates')], ['archive', t('archive')]] as const : [],
    ]} />
    {tab === 'wallet' ? <Wallets admin={admin} /> : tab === 'window' ? <WindowChecks admin={admin} />
      : admin && <Suspense fallback={t('app:loading')}><Tools tab={tab} /></Suspense>}
  </>
}

function Wallets({ admin }: { admin: boolean }) {
  const { t } = useTranslation('billing')
  const wallets = useResource('reconcile', {})
  const [id, setId] = useState('')
  const current = wallets.data?.items.find(w => w.owner_id === id)
  return <>
    <ReadState query={wallets} />
    {wallets.data && <>
      <Clock value={wallets.data.as_of} />
      <ListDetail title={t('user') + ' #' + id} onClose={() => setId('')} list={<>
        <Records rows={wallets.data.items} caption={t('reconciliation')} getRowId={w => w.owner_id} pageSize={25} columns={[
          { header: t('user'), cell: ({ row }) => <button type="button" className="min-h-row underline" onClick={() => setId(row.id)}>#{row.id}</button> },
          { header: t('booked'), accessorFn: w => w.booked + ' ' + w.currency }, { header: t('held'), accessorKey: 'held' },
          { header: t('status'), accessorFn: w => t(w.matched ? 'matched' : 'mismatch') },
        ]} />
      </>}>
        {current && <Section key={current.owner_id} title={t('user') + ' #' + id + ' · ' + current.currency}>
          <Details items={[[t('booked'), current.booked], [t('expectedBooked'), current.expected_booked],
            [t('held'), current.held], [t('expectedHeld'), current.expected_held]]} />
          {admin && current.currency === 'USD' && <Command op="adjustBalance" label={t('adjust')} action="adjust" invalidate={['reconcile']}
            confirm={form => t('confirmAdjustment') + ' #' + id + ' · ' + form.get('change') + ' USD'}
            params={(form, header) => ({ header, body: { owner_id: id, reason: String(form.get('reason')),
              change: { currency: current.currency, amount: String(form.get('change')) } } })}>
            <div className="grid gap-3 md:grid-cols-2">
              <Field label={t('change')} control={<Input name="change" pattern="-?[0-9]+([.][0-9]+)?" required />} />
              <Field label={t('reason')} control={<Input name="reason" required />} />
            </div>
          </Command>}
          {admin && !current.matched && <Command op="rebuildWallet" action="rebuild" danger invalidate={['reconcile']}
            confirm={t('rebuildWallet') + ' #' + id + ' · ' + current.expected_booked + ' ' + current.currency}
            label={t('rebuildWallet')} params={(_, header) => ({ header, path: { id } })} />}
        </Section>}
      </ListDetail>
    </>}
  </>
}

function WindowChecks({ admin }: { admin: boolean }) {
  const { t } = useTranslation('billing')
  const checks = useResource('reconcileWindows', {})
  const [id, setId] = useState('')
  const current = checks.data?.items.find(w => w.id === id)
  return <>
    <ReadState query={checks} />
    {checks.data && <>
      <Clock value={checks.data.as_of} />
      <ListDetail title={t('windowChecks') + ' #' + id} onClose={() => setId('')} list={<>
        <Records rows={checks.data.items} caption={t('windowChecks')} getRowId={r => r.id} pageSize={25} columns={[
          { header: t('scope'), cell: ({ row }) => <button type="button" className="min-h-row underline" onClick={() => setId(row.id)}>{row.original.scope} #{row.id}</button> },
          { header: t('period'), accessorKey: 'dimension' }, { header: t('used'), accessorKey: 'used' },
          { header: t('held'), accessorKey: 'held' }, { header: t('status'), accessorFn: w => t(w.matched ? 'matched' : 'mismatch') },
        ]} />
      </>}>
        {current && <Section title={current.scope + ' · #' + id} key={id}>
          <Details items={[[t('used'), current.used], [t('expectedUsed'), current.expected_used],
            [t('held'), current.held], [t('expectedHeld'), current.expected_held]]} />
          {admin && !current.matched && <Command op="rebuildWindow" action="rebuild_window" danger invalidate={['reconcileWindows']}
            label={t('rebuildWindow')} confirm={t('rebuildWindow') + ' · ' + current.scope + ' #' + id}
            params={(_, header) => ({ header, path: { id } })} />}
        </Section>}
      </ListDetail>
    </>}
  </>
}
