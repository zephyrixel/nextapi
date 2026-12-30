import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams } from 'react-router'
import { api } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import { JobItems } from './JobItems'
import { useJobs } from './queries'
import type { JobItem } from './types'

export function JobList() {
  const { t } = useTranslation('jobs')
  const { id } = useParams()
  const jobs = useJobs(id)
  const groups = new Map<string, JobItem[]>()
  for (const item of jobs.data ?? []) {
    const batch = groups.get(item.batch_id) ?? []
    batch.push(item)
    groups.set(item.batch_id, batch)
  }
  return <section className="mx-auto grid min-w-0 max-w-4xl gap-4">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t('title')}</h1>
      <nav className="flex gap-4 text-action underline">
        <Link to={id ? '/jobs' : '/dashboard'}>{t('back')}</Link>
        <Link to="/jobs/new">{t('new')}</Link>
      </nav>
    </header>
    <RequestStatus state={jobs} />
    {jobs.data?.length === 0 && <p>{t('empty', { ns: 'app' })}</p>}
    {[...groups].map(([key, items]) => <JobItems key={key} items={items} />)}
  </section>
}

export { JobList as JobDetail }

export function JobCreate() {
  const { t } = useTranslation('jobs')
  const navigate = useNavigate()
  const keys = useRead('listKeys', {})
  const [grant, setGrant] = useState('')
  const group = keys.data?.items.find(k => k.id === grant)?.group_ids[0]
  const catalog = useRead('capabilities', { query: { operation: 'images', ...(group && { group_id: group }) } }, !!group)
  const [operation, setOperation] = useState(() => crypto.randomUUID())
  const create = useMutation({
    mutationFn: (data: FormData) => api('createImages', {
      header: { 'Idempotency-Key': operation },
      body: { grant_id: grant, request: { model: String(data.get('model')), prompt: String(data.get('prompt')), n: Number(data.get('count')) } },
    }),
    onSuccess: ({ id }) => navigate('/jobs/' + id, { replace: true }),
    gcTime: 0,
  })
  const models = catalog.data?.entries.filter(c => c.billable && c.access_mode === 'oauth').flatMap(c => c.models) ?? []
  return <form className="panel mx-auto grid min-w-0 max-w-xl gap-4"
    onChange={() => setOperation(crypto.randomUUID())}
    onSubmit={e => { e.preventDefault(); create.mutate(new FormData(e.currentTarget)) }}>
    <h1 className="page-title">{t('new')}</h1>
    <RequestStatus state={keys} />
    <Field label={t('grant')} required control={<select className="control" value={grant} onChange={e => setGrant(e.target.value)}>
      <option value="">—</option>
      {keys.data?.items.filter(k => k.active).map(k => <option key={k.id} value={k.id}>{k.label} · #{k.id}</option>)}
    </select>} />
    {group && <RequestStatus state={catalog} />}
    {catalog.data && !models.length && <p>{t('noModel')}</p>}
    <Field label={t('model')} control={<select className="control" required name="model">
      {models.map(m => <option key={m}>{m}</option>)}
    </select>} />
    <Field label={t('prompt')} control={<textarea className="control" rows={5} name="prompt" maxLength={4096} required />} />
    <Field label={t('count')} hint={t('billing')} control={<input className="control" required name="count" type="number" min="1" max="4" defaultValue="1" />} />
    <RequestStatus state={create} />
    <Button type="submit" intent="primary" disabled={!models.length} busy={create.isPending} label={t('submit')} />
    <Link className="text-action underline" to="/jobs">{t('back')}</Link>
  </form>
}
