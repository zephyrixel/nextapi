import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Field } from '../../shared/ui/Field'
import { ActionForm, Input, intent } from './shared'

export function Inspection({ editable }: { editable: boolean }) {
  const { t } = useTranslation('simulation')
  const [data, setData] = useState<Schema['Diagnostic']>()
  const confirmed = data?.review?.confirmed_units
  const cached = data?.call.cached_input_tokens ?? data?.review?.confirmed_cached_input
  const tier = data?.call.service_tier ?? data?.review?.confirmed_tier
  async function inspect(id: string) {
    setData(await api('diagnoseCall', { path: { id } }))
  }
  return (
    <section className="grid gap-3 border-t border-subtle pt-5">
      <ActionForm label={t('diagnose')} submit={form => inspect(String(form.get('call')))}>
        <Input name="call" numeric />
      </ActionForm>
      {data && <>
        <p>{t('call')} #{data.call.id} · {t(data.call.billing_status)} · {data.call.amount ?? '—'} USD</p>
        {cached != null && <p>{t('cachedInput')} · {cached}</p>}
        {tier && <p>{t('serviceTier')} · {tier}</p>}
        {data.attempts.map(a => <p key={a.id}>
          {t('attempt')} {a.sequence} · #{a.account_id} · {a.acceptance} · {t('cost')} {a.cost?.amount ?? '—'} USD
        </p>)}
        {data.review?.status === 'open' && (
          <div key={data.call.id} className="grid gap-3">
            <p>{t('reason')} · {data.review.reason}</p>
            {editable && ['settle', ...(data.call.delivery === 'unsent' ? ['release'] : [])].map(action => (
              <ActionForm key={action} label={t(action)} submit={async form => {
                const body = {
                  reason: String(form.get('reason')), evidence_ids: [String(form.get('evidence'))],
                  decision: action === 'settle' ? 'complete' : 'not_accepted',
                  input_units: form.has('input_units') ? Number(form.get('input_units')) : null,
                  units: action === 'settle' ? Number(form.get('units')) : null,
                }
                await api('resolveReview', { path: { id: data.call.id }, header: intent(), body })
                await inspect(data.call.id)
              }}>
                <Input name="evidence" />
                <Input name="reason" />
                {action === 'settle' && data.review?.requires_input && <Field
                  label={t('inputTokens')}
                  control={<input required className="control" name="input_units" type="number"
                    readOnly={data.review.confirmed_input != null} defaultValue={data.review.confirmed_input ?? ''}
                    min={0} step={1} inputMode="numeric" />}
                />}
                {action === 'settle' && <Field
                  label={t('units')}
                  hint={confirmed == null ? '' : t('confirmed', { count: confirmed })}
                  control={<input required className="control" name="units" type="number"
                    min={confirmed ?? 0} step={1} inputMode="numeric" />}
                />}
              </ActionForm>
            ))}
          </div>
        )}
      </>}
    </section>
  )
}
