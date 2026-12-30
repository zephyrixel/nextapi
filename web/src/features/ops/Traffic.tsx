import { Resolution } from '../billing/Reviews'
import { useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { Link, useParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { api, type Params } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function UsageExplorer() {
  const { t, i18n } = useTranslation('ops')
  const [query, setQuery] = useState<Params<'traffic'>['query']>({})
  const traffic = useRead('traffic', { query: query ?? {} })
  const data = traffic.data
  const resolve = useMutation({
    mutationFn: (id: string) => api('acknowledgeAlert', {
      path: { id }, body: 'resolve_error', header: { 'Idempotency-Key': crypto.randomUUID() },
    }), onSettled: () => traffic.refetch(),
  })
  return <div className="grid min-w-0 gap-4">
    <h1 className="page-title">{t('traffic')}</h1>
    <form className="panel grid min-w-0 gap-3 sm:grid-cols-4 sm:items-end" onSubmit={event => {
      event.preventDefault()
      const fields = new FormData(event.currentTarget)
      setQuery(Object.fromEntries([...fields].filter(([,value]) => !!value)))
    }}>
      {(['group_id','user_id','grant_id'] as const).map(key => <Field key={key} label={t(key)} control={
        <input className="control" name={key} inputMode="numeric" pattern="[0-9]+" />
      } />)}
      <Button type="submit" intent="primary" label={t('filter')} busy={traffic.isFetching} />
    </form>
    <RequestStatus state={traffic} />
    {data && <>
      <section className="panel grid gap-2">
        <h2 className="text-lg font-semibold">{t('requests')} · {data.total} · {data.charged} USD</h2>
        <p className="text-sm text-secondary">{t('latencies')}</p>
        <ul className="grid gap-2">
          {data.hours.map(h => <li className="flex flex-wrap justify-between gap-2 border-t border-subtle pt-2 tabular-nums" key={h.hour}>
            <time>{new Date(h.hour).toLocaleString(i18n.language)}</time>
            <span>{h.requests} · {t('failed')} {h.failed}</span>
            <span>{h.p50_ms ?? '—'} / {h.p95_ms ?? '—'} / {h.p99_ms ?? '—'} ms</span>
          </li>)}
        </ul>
      </section>
      <div className="grid items-start gap-4 lg:grid-cols-2">
        <section className="panel grid min-w-0 gap-3">
          <h2 className="text-lg font-semibold">{t('errors')}</h2>
          <RequestStatus state={resolve} />
          {!data.errors.length && <p>{t('empty', { ns: 'app' })}</p>}
          {data.errors.map(e => <article key={e.call_id} className="grid gap-1 border-t border-subtle pt-2">
            <strong>#{e.call_id} · {e.cause} · {e.duration_ms} ms</strong>
            <p className="text-sm text-secondary">{new Date(e.at).toLocaleString(i18n.language)} · {t('user_id')} {e.user_id} · {t('grant_id')} {e.grant_id}</p>
            {e.resolved ? <p>{t('resolved')}</p> : <Button disabled={resolve.isPending} intent="secondary" label={t('resolve')} onClick={() => resolve.mutate(e.call_id)} />}
          </article>)}
        </section>
        <section className="panel grid min-w-0 gap-3">
          <h2 className="text-lg font-semibold">{t('recent')}</h2>
          {data.calls.map(c => <Link key={c.call_id} to={'/admin/calls/' + c.call_id} className="grid gap-1 break-all border-t border-subtle pt-2">
            <span className="text-action underline">#{c.call_id} · {c.model}</span>
            <span className="text-sm">{c.state} · {c.amount ?? '—'} USD · {t('attempts')} {c.attempts}</span>
          </Link>)}
        </section>
      </div>
    </>}
  </div>
}

export function CallTimeline() {
  const { t } = useTranslation('ops')
  const { id = '' } = useParams()
  const request = useRead('diagnoseCall', { path: { id } })
  const data = request.data
  return <div className="mx-auto grid max-w-2xl gap-4">
    <h1 className="page-title">{t('timeline')} · #{id}</h1>
    <RequestStatus state={request} />
    {data && <section className="panel grid min-w-0 gap-4 break-words">
      <h2 className="font-semibold">{data.call.model} · {data.call.billing_status} · {data.call.amount ?? '—'} USD</h2>
      <Resolution data={data} refresh={() => void request.refetch()} />
      {data.attempts.map(a => <article key={a.id} className="grid gap-2 border-t border-subtle pt-2">
        <h3>#{a.sequence} · {t('account')} {a.account_id} · {a.acceptance}</h3>
        <p>{a.cause} · {a.cost?.amount ?? '—'} USD</p>
        <p>{t('first')} {a.first_output_ms ?? '—'} ms · {t('duration')} {data.stages.find(s => s.name === 'attempt_' + a.sequence)?.duration_ms ?? '—'} ms</p>
      </article>)}
    </section>}
    <Link className="text-action underline" to="/admin/usage">{t('traffic')}</Link>
  </div>
}
