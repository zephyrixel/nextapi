import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command, Details, Section, useMember } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function Resolution({ data }: { data: Schema['Diagnostic'] }) {
  const { t } = useTranslation('billing')
  const { can } = useMember()
  const [decision, setDecision] = useState('complete')
  const { review, call } = data
  if (!review || review.call_id !== call.id) return null
  return <Section title={t('reviews') + ' · #' + review.id}>
    <Details items={[
      [t('reason'), review.reason], [t('status'), review.status],
      [t('metered'), call.units?.map(m => m.dimension + ' ' + m.value + ' ' + m.unit).join(', ') || '—'],
      [t('confirmed'), review.confirmed_units], [t('input'), review.confirmed_input],
      [t('cached'), review.confirmed_cached_input], [t('tier'), review.confirmed_tier],
    ]} />
    {can('review') && review.status === 'open' && ['unsent','headers_only','bound','ended'].includes(call.delivery) &&
      <Command op="resolveReview" action="review" label={t('decide')} invalidate={['listReviews', 'diagnoseCall', 'traffic']}
        confirm={form => t('confirmReview') + ' #' + call.id + ' · ' + t(decision) + ' · ' + (form.get('units') ?? '—')}
        params={(form, header) => {
          const reason = String(form.get('reason')).trim()
          const evidence_ids = String(form.get('evidence_ids')).trim().split(/[\s,]+/).filter(Boolean)
          const units = form.has('units') ? Number(form.get('units')) : null
          const input_units = form.has('input_units') ? Number(form.get('input_units')) : null
          if (!reason || !evidence_ids.length || (input_units != null && units != null && input_units > units)) return null
          return { header, path: { id: call.id }, body: { decision, reason, evidence_ids, units, input_units } }
        }}>
        <Field label={t('decision')} control={<select className="control" value={decision} onChange={e => setDecision(e.target.value)}>
          <option value="complete">{t('complete')}</option>
          {call.delivery === 'unsent' && <option value="not_accepted">{t('not_accepted')}</option>}
        </select>} />
        <Field label={t('evidence')} control={<Input name="evidence_ids" required />} />
        <Field label={t('reason')} control={<textarea className="control" name="reason" required />} />
        {decision === 'complete' && <div className="grid gap-3 md:grid-cols-2">
          <Field label={t('units')} control={<Input name="units" type="number" min={review.confirmed_units ?? 0} required />} />
          {review.requires_input && <Field label={t('input')} control={<Input name="input_units" type="number" min={0}
            defaultValue={review.confirmed_input ?? ''} readOnly={review.confirmed_input != null} required />} />}
        </div>}
      </Command>}
  </Section>
}
