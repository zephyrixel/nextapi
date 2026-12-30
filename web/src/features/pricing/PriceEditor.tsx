import { useState } from 'react'
import { useForm } from '@tanstack/react-form'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command } from '@/features/ops/admin'
import { meter } from '@/features/routing/simulation'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

const bases = ['requested', 'channel', 'upstream', 'response'] as const
const decimal = { inputMode: 'decimal', pattern: '[0-9]+([.][0-9]+)?' } as const

interface Props {
  group: Schema['GroupView']
  model: string
  operation: string
  invalidate: () => void
}

export function PriceEditor({ group, model, operation, invalidate }: Props) {
  const { t } = useTranslation('pricing')
  const [published, setPublished] = useState('')
  const measure = meter(operation)
  const tokens = measure.dimension === 'total_tokens'
  const form = useForm({ defaultValues: { split: false, steps: Array<{ id: string }>() } })
  return <>
    <Command op="createPrice" action="create_price" label={t('publish')}
      onEdit={() => { setPublished(''); invalidate() }}
      confirm={data => t('confirm', { model, amount: data.get('amount'), quantity: data.get('denominator') })}
      params={(data, header) => {
        const value = (name: string) => String(data.get(name) ?? '')
        const from = new Date(value('from'))
        const to = new Date(value('to'))
        const basis = bases.find(k => k === value('basis'))
        const { split, steps } = form.state.values
        const tiers = split ? [] : steps.map(({ id }) => ({ units_from: value('from-' + id), unit_price: value('rate-' + id) }))
        const multipliers = value('factors').trim().split(/[\s,]+/).filter(Boolean)
        if (multipliers.length > 8 || multipliers.some(m => !/^[0-9]+([.][0-9]+)?$/.test(m))) return null
        if (!basis || from >= to || tiers.some((row, i) => Number(row.units_from) <= Number(tiers[i - 1]?.units_from ?? 0))) return null
        return { header, body: {
          group_id: group.id, model, model_basis: basis, ...measure, denominator: value('denominator'),
          price: { amount: value('amount'), currency: 'USD' }, source: value('source'),
          from: from.toISOString(), to: to.toISOString(), timezone: 'UTC', units_from: '0',
          multipliers, steps: tiers,
          ...split && { output_unit_price: value('output_unit_price'), cached_input_unit_price: value('cached_input_unit_price') || null },
          ...tokens && { flex_multiplier: value('flex_multiplier') || null },
        } }
      }} onDone={result => { setPublished(result.id); invalidate() }}>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t('basis')} control={<select name="basis" className="control">
          {bases.filter(b => b !== 'response' || tokens && ['openai', 'claude'].includes(group.platform))
            .map(k => <option value={k} key={k}>{t(k)}</option>)}
        </select>} />
        <Field label={t('source')} control={<select name="source" className="control">
          {['explicit','channel','catalog','approved'].map(k => <option value={k} key={k}>{t(k)}</option>)}
        </select>} />
        <Field label={t('price')} control={<Input name="amount" required {...decimal} />} />
        <Field label={t('quantity') + ' · ' + measure.unit} control={<Input name="denominator" type="number" required min={1} defaultValue={tokens ? 1000000 : 1} />} />
      </div>
      {tokens && <form.Field name="split">{field => <label className="flex min-h-touch items-center gap-2">
        <input type="checkbox" checked={field.state.value} onChange={e => field.handleChange(e.target.checked)} />{t('split')}</label>}</form.Field>}
      <form.Subscribe selector={state => state.values.split}>{split => split ? <>
        <Field label={t('output')} control={<Input required name="output_unit_price" {...decimal} />} />
        <Field label={t('cache')} control={<Input name="cached_input_unit_price" {...decimal} />} />
      </> : <form.Field name="steps" mode="array">{field => <div className="grid gap-3">
        <p className="text-sm text-muted-foreground">{t('tiersHint')}</p>
        {field.state.value.map(({ id }, index) => <div key={id} data-row-id={id} className="grid items-end gap-2 border-t pt-2 sm:grid-cols-2">
          <Field label={t('threshold')} control={<Input name={'from-' + id} type="number" min={1} max="4294967295" required />} />
          <Field label={t('price')} control={<Input name={'rate-' + id} {...decimal} required />} />
          <Button label={t('remove', { n: index + 1 })} intent="secondary" onClick={() => { void field.removeValue(index); invalidate() }} />
        </div>)}
        <Button label={t('add')} intent="secondary" disabled={field.state.value.length >= 32}
          onClick={() => { field.pushValue({ id: crypto.randomUUID() }); invalidate() }} />
      </div>}</form.Field>}</form.Subscribe>
      {tokens && <Field label={t('flex')} control={<Input name="flex_multiplier" {...decimal} />} />}
      <Field label={t('factors')} control={<Input name="factors" />} />
      {['from','to'].map(name => <Field key={name} label={t(name)} control={<Input name={name} type="datetime-local" required />} />)}
    </Command>
    {published && <p role="status">{t('published')} #{published} · {t('again')}</p>}
  </>
}
