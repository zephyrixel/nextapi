import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { ActionForm, Input, intent } from './shared'
import { Field } from '../../shared/ui/Field'

export function Pricing({ group, model }: { group: string; model: string }) {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const [preview, setPreview] = useState<Schema['Preview']>()
  return (
    <section className="grid min-w-0 content-start gap-4">
      <h3 className="font-semibold">{t('model')} · {model}</h3>
      <ActionForm label={t('publish')} submit={async data => {
        const output = String(data.get('outputPrice')).trim()
        const cached = String(data.get('cachedInputPrice')).trim()
        const flex = String(data.get('flexMultiplier')).trim()
        await api('createPrice', {
          header: intent(),
          body: {
            group_id: group, model, model_basis: 'requested', dimension: 'total_tokens', source: 'explicit',
            unit: 'token', price: { amount: String(data.get('price')), currency: 'USD' }, denominator: '1',
            ...(output && { output_unit_price: output }),
            ...(cached && { cached_input_unit_price: cached }),
            ...(flex && { flex_multiplier: flex }),
            units_from: '0', multipliers: [], from: new Date().toISOString(), to: '2100-01-01T00:00:00Z', timezone: 'UTC',
          },
        })
        setPreview(undefined)
        await cache.invalidateQueries({ queryKey: ['models'] })
      }}>
        <Input name="price" initial="1" />
        <Field label={t('outputPrice')} hint={t('sameRate')}
          control={<input className="control" name="outputPrice" inputMode="decimal" />} />
        <Field label={t('cachedInputPrice')} hint={t('cacheHint')}
          control={<input className="control" name="cachedInputPrice" inputMode="decimal" />} />
        <Field label={t('flexMultiplier')} hint={t('flexHint')}
          control={<input className="control" name="flexMultiplier" inputMode="decimal" />} />
      </ActionForm>
      <ActionForm label={t('preview')} submit={async data => {
        setPreview(undefined)
        setPreview(await api('previewRoute', { body: {
          group_id: group, model, operation: 'chat', transport: 'sse', required_features: [],
          service_tier: String(data.get('serviceTier')),
          cached_input_tokens: Number(data.get('cachedInput')),
          meter: [
            { dimension: 'input_tokens', unit: 'token', value: String(data.get('inputTokens')) },
            { dimension: 'output_tokens', unit: 'token', value: String(data.get('outputTokens')) },
          ],
        } }))
      }}>
        <Field label={t('serviceTier')} control={
          <select name="serviceTier" className="control">
            <option value="default">{t('standardTier')}</option>
            <option value="flex">Flex</option>
          </select>
        } />
        <Input name="inputTokens" initial="10" numeric />
        <Field label={t('cachedInput')}
          control={<input required className="control" type="number" min="0" name="cachedInput" defaultValue="0" />} />
        <Input name="outputTokens" initial="8" numeric />
      </ActionForm>
      {preview && (
        <div role="status" className="rounded-control bg-canvas p-3">
          <p>v{preview.revision} · {t('estimatedCharge')} {preview.price?.amount} USD</p>
          <ol>{preview.candidates.map(c => <li key={c.account_id}>{c.rank}. #{c.account_id} · {c.upstream_model}</li>)}</ol>
          {preview.exclusions.map(c => <p key={c.account_id}>#{c.account_id} · {t('disabled')}</p>)}
        </div>
      )}
    </section>
  )
}
