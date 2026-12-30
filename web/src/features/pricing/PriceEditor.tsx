import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

interface Target { group: string; model: string; operation: string }

export function PriceEditor({ group, model, operation }: Target) {
  const { t } = useTranslation('pricing')
  const [intent, setIntent] = useState(() => crypto.randomUUID())
  const images = operation === 'images'
  const publish = useMutation({
    mutationFn: (body: Schema['PriceCreate']) => api('createPrice', {
      body, header: { 'Idempotency-Key': intent },
    }),
  })
  return <form className="panel grid min-w-0 gap-3" onChange={() => {
    setIntent(crypto.randomUUID())
    publish.reset()
  }} onSubmit={e => {
    e.preventDefault()
    const fields = new FormData(e.currentTarget)
    const value = (name: string) => String(fields.get(name))
    const from = new Date(value('from'))
    const to = new Date(value('to'))
    if (from >= to) return window.alert(t('rangeError'))
    if (!confirm(t('confirm', { model, amount: value('amount'), quantity: value('denominator') }))) return
    publish.mutate({
      group_id: group, model, model_basis: value('basis') as Schema['ModelBasis'],
      dimension: images ? 'images' : 'total_tokens', unit: images ? 'image' : 'token',
      denominator: value('denominator'), price: { amount: value('amount'), currency: 'USD' },
      source: 'explicit', from: from.toISOString(), to: to.toISOString(), timezone: 'UTC',
      units_from: '0', multipliers: [],
    })
  }}>
    <h2 className="text-lg font-semibold">{t('new')}</h2>
    <fieldset className="grid min-w-0 gap-3" disabled={publish.isPending}>
      <Field label={t('basis')} control={<select name="basis" className="control">
        {['requested','channel','upstream'].map(k => <option key={k} value={k}>{t(k)}</option>)}
      </select>} />
      <Field label={t('price')} control={<input name="amount" className="control" required inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" />} />
      <Field label={t(images ? 'images' : 'tokens')} control={<input name="denominator" className="control" type="number" required min={1} defaultValue={images ? 1 : 1000000} />} />
      {['from','to'].map(name => <Field key={name} label={t(name)} control={
        <input className="control" name={name} type="datetime-local" required />
      } />)}
    </fieldset>
    <Button intent="primary" type="submit" busy={publish.isPending} disabled={publish.isSuccess} label={t('publish')} />
    <RequestStatus state={publish} />
    {publish.data && <p role="status">{t('published')} #{publish.data.id}</p>}
  </form>
}

export function PricePreview({ group, model, operation }: Target) {
  const { t } = useTranslation('pricing')
  const quote = useMutation({
    mutationFn: () => api('previewPrice', { body: {
      group_id: group, model, operation, transport: 'json', required_features: [],
    } }),
  })
  const data = quote.data
  return <section className="panel grid min-w-0 gap-3 break-words">
    <h2 className="text-lg font-semibold">{t('preview')}</h2>
    <p className="text-secondary">{t('hint')}</p>
    <Button label={t('check')} intent="secondary" busy={quote.isPending} onClick={() => quote.mutate()} />
    <RequestStatus state={quote} />
    {data && <>
      <p>{data.public_model} → {data.channel_model} · {t(data.model_basis)}</p>
      <p>{t('price')} · {data.price?.amount ?? '—'}</p>
      <p>{t('profit')} · {data.profit?.amount ?? '—'}</p>
      <h3>{t('candidates')}</h3>
      {!data.candidates.length && <p>{t('empty', { ns: 'app' })}</p>}
      {data.candidates.map(c => <p key={c.account_id}>#{c.account_id} · {c.platform} · {c.upstream_model}</p>)}
      {data.exclusions.map(c => <p key={c.account_id}>#{c.account_id} · {c.reason}</p>)}
    </>}
  </section>
}
