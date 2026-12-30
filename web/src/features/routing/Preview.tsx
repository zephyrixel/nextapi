import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { Details, Records } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Button } from '@/shared/ui/Button'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { meter, transports } from './meter'

type Target = { model: string; operation: string }
export function TargetFields({ models, model, setModel, operation, setOperation }: Target & {
  models: string[]; setModel: (v: string) => void; setOperation: (v: string) => void
}) {
  const { t } = useTranslation('routing')
  return <>
    <Field label={t('model')} control={<select className="control" value={model} onChange={e => setModel(e.target.value)}>
      {models.map(m => <option key={m}>{m}</option>)}
    </select>} />
    <Field label={t('operation')} control={<select className="control" value={operation} onChange={e => setOperation(e.target.value)}>
      {Object.keys(transports).map(op => <option key={op}>{op}</option>)}
    </select>} />
  </>
}

export function Preview({ group, model, operation, op, revision }: Target & { group: string; revision?: number; op: 'previewRoute' | 'previewPrice' }) {
  const { t } = useTranslation('routing')
  const [split, setSplit] = useState(false)
  const quote = useMutation({ gcTime: 0, mutationFn: async (body: Schema['PreviewRequest']) => ({ value: await api(op, { body }), revision }) })
  const measure = meter(operation)
  const result = quote.data?.revision === revision ? quote.data?.value : undefined
  return <>
    <form className="grid gap-3" onChange={() => quote.reset()} onSubmit={event => {
      event.preventDefault()
      if (quote.isPending) return
      const form = new FormData(event.currentTarget)
      const at = String(form.get('at'))
      const units = form.get('units')
      quote.mutate({
        group_id: group, model, operation, transport: String(form.get('transport')),
        required_features: form.has('tools') ? ['tools'] : [],
        ...at && { at: new Date(at).toISOString() },
        ...split ? { meter: ['input', 'output'].map(key => ({
          dimension: key + '_tokens', unit: 'token', value: String(form.get(key)),
        })), cached_input_tokens: Number(form.get('cached')) } : units && { meter: [{ ...measure, value: String(units) }] },
      })
    }}>
      <fieldset className="grid min-w-0 gap-3" disabled={quote.isPending}>
        <Field label={t('transport')} control={<select className="control" name="transport">
          {transports[operation]?.map(name => <option key={name}>{name}</option>)}
        </select>} />
        <Field label={t('at')} control={<Input type="datetime-local" name="at" />} />
        {['chat','responses','messages','live'].includes(operation) && <label className="flex min-h-touch items-center gap-2">
          <input name="tools" type="checkbox" />{t('features')}</label>}
        {measure.dimension === 'total_tokens' && <label className="flex min-h-touch items-center gap-2">
          <input type="checkbox" checked={split} onChange={e => setSplit(e.target.checked)} />{t('split')}</label>}
        {split ? ['input','output','cached'].map(key => <Field key={key} label={t(key)}
          control={<Input type="number" min="0" max="4294967295" name={key} defaultValue={0} required />} />)
          : <Field label={t('units') + ' · ' + measure.unit} control={<Input type="number" name="units" min="0" max="4294967295" />} />}
      </fieldset>
      <Button type="submit" intent="secondary" busy={quote.isPending} label={t(op === 'previewPrice' ? 'quote' : 'preview')} />
      <RequestStatus state={quote} />
    </form>
    {result && <div className="grid min-w-0 grid-cols-1 gap-4 border-t pt-4" aria-live="polite">
      <Details items={[
        [t('model'), result.public_model + ' → ' + result.channel_model], [t('rule'), result.matched_rule ?? t('none')],
        [t('source'), result.pricing_source], [t('basis'), result.model_basis],
        [t('price'), result.price && result.price.amount + ' ' + result.price.currency],
        [t('profit'), result.profit && result.profit.amount + ' ' + result.profit.currency],
      ]} />
      <Records caption={t('candidates')} rows={result.candidates} getRowId={c => c.account_id} columns={[
        { header: t('rank'), accessorKey: 'rank' }, { header: t('account'), accessorFn: c => c.platform + ' · ' + c.account_id },
        { header: t('upstream'), accessorKey: 'upstream_model' }, { header: t('factors'), accessorFn: c => c.factors.join(', ') },
      ]} />
      {result.exclusions.length > 0 && <Records caption={t('exclude')} rows={result.exclusions} getRowId={e => e.account_id} columns={[
        { header: t('account'), accessorKey: 'account_id' }, { header: t('exclude'), accessorKey: 'reason' },
      ]} />}
    </div>}
  </>
}
