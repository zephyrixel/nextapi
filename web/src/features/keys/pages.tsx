import { useLayoutEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Link, useLocation, useNavigate, useParams, useSearchParams } from 'react-router'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { ConnectionGuide } from './ConnectionGuide'
import { KeyForm } from './KeyForm'
import { KeyStatus, KeyTable } from './KeyTable'
import { useKey } from './queries'
import { Revoke } from './Revoke'

export function KeyList() {
  const { t, i18n } = useTranslation('keys')
  const [params] = useSearchParams()
  const navigate = useNavigate()
  const creating = params.get('create') === '1'
  const previous = useRef(false)
  const heading = useRef<HTMLHeadingElement>(null)
  const createLink = useRef<HTMLAnchorElement>(null)
  useLayoutEffect(() => {
    if (previous.current === creating) return
    previous.current = creating
    window.scrollTo(0, 0)
    const target = creating ? heading.current : createLink.current
    target?.focus({ preventScroll: true })
  }, [creating])
  const workspace = useRead('getWorkspace', {})
  const keys = useRead('listKeys', {}, !creating)
  return <>
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h1 ref={heading} className="page-title" id="keys" tabIndex={-1}>{t(creating ? 'create' : 'title')}</h1>
        <p className="text-sm text-muted-foreground">{t(creating ? 'createHelp' : 'hint')}
          {!creating && keys.isSuccess && <time dateTime={keys.data.as_of}> · {t('updated')} {formatInstant(keys.data.as_of, i18n.language)}</time>}</p>
      </div>
      {creating ? <Link to="/keys">{t('title')}</Link> : <Link ref={createLink} className="primary-link" to="/keys?create=1">{t('create')}</Link>}
    </header>
    {(workspace.isError || keys.isError) && <Notice kind="danger" title={t('app:unavailable')} action={
      <Button intent="secondary" label={t('retry')} onClick={() => {
        if (keys.isError) void keys.refetch()
        if (workspace.isError) void workspace.refetch()
      }} />
    } />}
    {creating ? <div className="grid items-start gap-4 lg:grid-cols-[3fr_2fr]">
      <section className="panel min-w-0">
        {workspace.isPending && <RequestStatus state={workspace} />}
        {workspace.isSuccess && <KeyForm groups={workspace.data.groups} close={() => void navigate('/keys', { replace: true })} />}
      </section>
      <ConnectionGuide />
    </div> : <>
      {keys.isPending && <RequestStatus state={keys} />}
      {keys.isSuccess && <KeyTable rows={keys.data.items} groups={workspace.isSuccess ? workspace.data.groups : []} refreshing={keys.isFetching} />}
      <ConnectionGuide />
    </>}
  </>
}

export function KeyEditor() {
  const { t, i18n } = useTranslation('keys')
  const { id = '' } = useParams()
  const { state } = useLocation()
  const navigate = useNavigate()
  const key = useKey(id)
  const workspace = useRead('getWorkspace', {})
  const item = key.isSuccess ? key.data.value : undefined
  const tag = key.data?.tag
  const back = { replace: true, state: { list: state?.list, row: id } }
  return <>
    <header className="flex flex-wrap items-center justify-between gap-3">
      <h1 className="page-title">{t(item?.active ? 'edit' : 'metadata')}</h1>
      <Link to="/keys" {...back}>{t('title')}</Link>
    </header>
    <RequestStatus state={key} />
    {(key.isError || workspace.isError) && <Button label={t('retry')} intent="secondary"
      onClick={() => { void key.refetch(); void workspace.refetch() }} />}
    {item && <div key={id} className="grid items-start gap-4 lg:grid-cols-[3fr_2fr]">
      <section className="panel grid min-w-0 gap-4">
        <div className="flex flex-wrap justify-between gap-2">
          <h2 className="font-semibold">{item.label} · <span className="font-mono">#{item.id}</span></h2>
          <KeyStatus item={item} />
        </div>
        {!item.active ? <div className="grid gap-2">
          <p>{t('group')} · #{item.group_ids.join(', ')}</p>
          <p>{t('quota')} · {item.quota?.amount ?? t('unlimited')}</p>
          <p>{t('expires')} · {item.expires_at ? formatInstant(item.expires_at, i18n.language, 'UTC') : t('never')}</p>
          <p>{item.address_policy.join(', ') || t('any')}</p>
        </div> : <>
          <RequestStatus state={workspace} />
          {!tag && <Notice kind="warning" title={t('app:stale')} />}
          {workspace.isSuccess && <KeyForm current={item} tag={key.isFetching ? undefined : tag}
            groups={workspace.data.groups} close={() => void navigate('/keys', back)} />}
          {tag && <Revoke item={item} tag={tag} disabled={key.isFetching} />}
        </>}
      </section>
      <ConnectionGuide />
    </div>}
  </>
}
