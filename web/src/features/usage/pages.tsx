import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useMatch } from 'react-router'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { Bulletins } from './Bulletins'
import { Inbox } from './Inbox'
import { CallTable } from './CallTable'
import { History } from './History'
import { Metrics, Summary } from './Summary'
import { historyLink, weekEnding } from './window'

function Recent({ asOf }: { asOf: string }) {
  const { t } = useTranslation('usage')
  const { from, to } = weekEnding(asOf)
  const calls = useRead('listUsage', { query: { from, to, limit: 5 } })
  return <section className="panel grid min-w-0 content-start gap-2">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="text-lg font-semibold">{t('recent')}</h2>
      <Link to={historyLink({ from, to })}>{t('all')}</Link>
    </div>
    <RequestStatus state={calls} />
    {calls.isError && <Button intent="secondary" label={t('retry')} onClick={() => void calls.refetch()} />}
    {calls.isSuccess && <CallTable rows={calls.data.items} from="/dashboard" refreshing={calls.isFetching} />}
  </section>
}

function Dashboard() {
  const { t, i18n } = useTranslation('usage')
  const workspace = useRead('getWorkspace', {})
  const data = workspace.isSuccess ? workspace.data : undefined
  const total = data?.usage.find(row => !row.day && !row.model)
  const [show, setShow] = useState(false)
  return <>
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 className="page-title">{t('title')}</h1>
        <p className="text-sm text-muted-foreground">{t('app:lastSeven')} · USD
          {data && <time dateTime={data.as_of}> · {t('asOf')} {new Date(data.as_of).toLocaleString(i18n.language, { timeZone: 'UTC' })} UTC</time>}
        </p>
      </div>
      <Link className="primary-link" to="/keys?create=1">{t('create')}</Link>
    </header>
    <Metrics total={total} />
    {workspace.isError && <Notice kind="danger" title={t('app:unavailable')} action={
      <Button intent="secondary" label={t('retry')} onClick={() => void workspace.refetch()} />
    } />}
    {workspace.isPending && <RequestStatus state={workspace} />}
    {total?.calls === 0 ? <section className="panel grid gap-2">
      <h2 className="text-lg font-semibold">{t('start')}</h2>
      <p>{t('first')}</p>
      <Link to="/models" state={{ fromWorkspace: 'workspace' }}>{t('models')}</Link>
    </section> : data && <Summary {...data} />}
    <div className="grid min-w-0 items-start gap-4 xl:grid-cols-3">
      <div className="min-w-0 xl:col-span-2">{data && <Recent asOf={data.as_of} />}</div>
      <aside className="grid min-w-0 gap-4">
        <Button intent="secondary" aria-expanded={show} label={t('updates')} onClick={() => setShow(!show)} />
        {show && <><Inbox /><Bulletins /></>}
        {data && <section className="panel grid gap-3">
          <h2 className="text-lg font-semibold">{t('groups')}</h2>
          {!data.groups.length && <p>{t('app:empty')}</p>}
          {data.groups.map(group => <div key={group.id}>
            <p className="font-medium">{group.name}</p>
            <p className="text-sm text-muted-foreground">{group.platform} · {group.rpm || '∞'} RPM · ×{group.price_factor}</p>
          </div>)}
        </section>}
      </aside>
    </div>
  </>
}

export function UsageOverview() {
  return useMatch('/usage') ? <History /> : <Dashboard />
}

export { CallDetails } from './CallTable'
export { ChatWorkspace } from './ChatWorkspace'
