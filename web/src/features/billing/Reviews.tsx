import { Link } from 'react-router'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Field } from '../../shared/ui/Field'
import { CommandForm } from '../../shared/ui/CommandForm'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function ReviewQueue() {
  const { t } = useTranslation('billing')
  const list = useRead('listReviews', {})
  return <section className="panel grid gap-4">
    <h1 className="page-title">{t('reviews')}</h1>
    <RequestStatus state={list} />
    {list.data?.items.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    {list.data?.items.map(row => <Link className="text-action underline" key={row.call_id} to={'/admin/calls/' + row.call_id}>
      #{row.call_id} · {row.status} · {row.reason}
    </Link>)}
  </section>
}

export function Resolution({ data, refresh }: { data: Schema['Diagnostic']; refresh: () => void }) {
  const { t } = useTranslation('billing')
  const review = data.review
  if (review?.status !== 'open') return null
  const choices = data.call.delivery === 'unsent' ? ['complete','not_accepted'] : ['complete']
  return <section className="grid gap-4">
    <h2>{t('reviews')} · {review.reason}</h2>
    {choices.map(decision => <details key={decision}>
      <summary className="cursor-pointer font-semibold">{t(decision)}</summary>
      <CommandForm label={t(decision)} confirm={t('confirmReview')} submit={async (form, header) => {
        await api('resolveReview', { path: { id: data.call.id }, header, body: {
          decision, reason: String(form.get('reason')), evidence_ids: [String(form.get('evidence'))],
          units: form.has('units') ? Number(form.get('units')) : null,
          input_units: form.has('input') ? Number(form.get('input')) : null,
        } })
        refresh()
      }}>
        <Field label={t('evidence')} control={<input className="control" name="evidence" required />} />
        <Field label={t('reason')} control={<input className="control" name="reason" required />} />
        {decision === 'complete' && <>
          <Field label={t('units')} control={<input className="control" name="units" type="number" min={review.confirmed_units ?? 0} required />} />
          {review.requires_input && <Field label={t('input')} control={<input className="control" name="input" type="number" min={0}
            defaultValue={review.confirmed_input ?? ''} readOnly={review.confirmed_input != null} required />} />}
        </>}
      </CommandForm>
    </details>)}
  </section>
}
