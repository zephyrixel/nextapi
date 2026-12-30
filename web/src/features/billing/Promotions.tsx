import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { ListDetail, Clock, Command, LoadMore, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Delivery } from './Issue'

export default function Promotions() {
  const { t } = useTranslation('billing')
  const [cursor, setCursor] = useState('')
  const [selected, setSelected] = useState('')
  const [delivery, setDelivery] = useState<Schema['Voucher']>()
  const list = useResource('listPromotions', { query: cursor ? { cursor } : {} })
  const changePage = (next: string) => { setCursor(next); setSelected('') }
  return <>
    <Button className="justify-self-start" intent="primary" label={t('createCampaign')} onClick={() => setSelected('new')} />
    {delivery && <Delivery value={delivery} close={() => setDelivery(undefined)} />}
    <ReadState query={list} />
    <ListDetail title={t('promotions')} onClose={() => setSelected('')} list={<>
      {list.data && <>
        <Records rows={list.data.items} caption={t('promotions')} getRowId={p => p.id} columns={[
          { header: t('campaign'), cell: ({ row }) => <button type="button" className="min-h-row underline" onClick={() => setSelected(row.id)}>{row.original.label}</button> },
          { header: t('status'), accessorFn: p => t('campaignState.' + p.state, { defaultValue: p.state }) },
          { header: t('value'), accessorKey: 'reward' }, { header: t('limit'), accessorFn: p => p.used + ' / ' + p.use_limit },
          { header: t('starts'), cell: ({ row }) => <Clock value={row.original.starts_at} /> },
          { header: t('expires'), cell: ({ row }) => <Clock value={row.original.ends_at} /> },
        ]} />
        <LoadMore cursor={list.data.next_cursor} next={changePage} back={cursor ? () => changePage('') : undefined} />
      </>}
    </>}>
      {selected === 'new' ? <Section title={t('createCampaign')}>
        <Command op="createPromotion" action="create_promotion" label={t('createCampaign')} invalidate={['listPromotions']}
          params={(data, header) => ({ header, body: offer(data) })} onDone={value => { setDelivery(value); changePage('') }}>
          <OfferFields />
        </Command>
      </Section> : selected && <Campaign key={selected} id={selected} />}
    </ListDetail>
  </>
}

function Campaign({ id }: { id: string }) {
  const { t } = useTranslation('billing')
  const [cursor, setCursor] = useState('')
  const path = { id }
  const query = useResource('getPromotion', { path })
  const uses = useResource('promotionUses', { path, query: cursor ? { cursor } : {} }, !!query.data?.used)
  const current = query.data
  if (!current) return <ReadState query={query} />
  const version = { 'If-Match': query.etag ?? `"${current.revision}"` }
  return <Section title={current.label} key={current.revision}>
    <p>{current.domain ?? '—'} · {current.used} / {current.use_limit}</p>
    {['active','scheduled','expired','exhausted'].includes(current.state) && <>
      <Command op="editPromotion" action="edit_promotion" label={t('saveCampaign')} invalidate={['getPromotion', 'listPromotions']}
        confirm={t('editCampaign') + ' · ' + current.label} params={(data, header) => ({ header: { ...header, ...version }, path, body: offer(data) })}>
        <OfferFields current={current} />
      </Command>
      <Command op="retirePromotion" action="retire_promotion" label={t('revoke')} danger confirm={t('confirmRevoke') + ' · ' + current.label}
        invalidate={['getPromotion', 'listPromotions']} params={(_, header) => ({ header: { ...header, ...version }, path })} />
    </>}
    {current.used > 0 && <>
      <ReadState query={uses} />
      {uses.data && <Records caption={t('uses')} rows={uses.data.items} getRowId={u => u.id} columns={[
        { header: t('user'), accessorKey: 'user_id' }, { header: t('value'), accessorKey: 'reward' },
        { header: t('settlement'), accessorKey: 'settlement_id' }, { header: t('redeemedAt'), cell: ({ row }) => <Clock value={row.original.used_at} /> },
      ]} />}
      <LoadMore cursor={uses.data?.next_cursor} next={setCursor} back={cursor ? () => setCursor('') : undefined} />
    </>}
  </Section>
}

function offer(data: FormData): Schema['PromotionInput'] {
  return { label: String(data.get('label')).trim(), reward: { amount: String(data.get('reward')), currency: 'USD' },
    domain: String(data.get('domain')).trim() || null, use_limit: Number(data.get('use_limit')),
    starts_at: new Date(String(data.get('starts_at'))).toISOString(), ends_at: new Date(String(data.get('ends_at'))).toISOString() }
}

function OfferFields({ current }: { current?: Schema['Promotion'] }) {
  const { t } = useTranslation('billing')
  const local = (value?: string) => {
    if (!value) return ''
    const date = new Date(value)
    return new Date(date.getTime() - date.getTimezoneOffset() * 60000).toISOString().slice(0, 16)
  }
  return <div className="grid min-w-0 gap-3 sm:grid-cols-2">
    <Field label={t('campaign')} control={<Input name="label" required defaultValue={current?.label} />} />
    <Field label={t('domain')} control={<Input name="domain" defaultValue={current?.domain ?? ''} />} />
    <Field label={t('value')} control={<Input name="reward" inputMode="decimal" required pattern="[0-9]+([.][0-9]+)?" defaultValue={current?.reward} />} />
    <Field label={t('limit')} control={<Input name="use_limit" type="number" required min={Math.max(1, current?.used ?? 0)} defaultValue={current?.use_limit} />} />
    <Field label={t('starts')} control={<Input name="starts_at" type="datetime-local" required defaultValue={local(current?.starts_at)} />} />
    <Field label={t('expires')} control={<Input name="ends_at" type="datetime-local" required defaultValue={local(current?.ends_at)} />} />
  </div>
}
