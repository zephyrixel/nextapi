import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, request, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { SiteTitle } from './SiteTitle'
import { Workspace } from './Workspace'
import { Inspection } from './Inspection'
import { Administration } from './Administration'

function Login({ enter }: { enter: (user: Schema['Me']) => void }) {
  const { t } = useTranslation('simulation')
  const [state, setState] = useState<'ready' | 'busy' | 'error'>('ready')
  return (
    <form className="panel mx-auto grid max-w-md gap-5 sm:mt-12" onSubmit={async event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      setState('busy')
      const result = await request('createSession', { body: { name: String(form.get('name')), password: String(form.get('password')) } })
      if (result.kind === 'success' && result.data.step === 'authenticated') enter(result.data.user)
      else setState('error')
    }}>
      <h1 className="page-title">{t('title')}</h1>
      <p className="text-secondary">{t('sandbox')}</p>
      <Field label={t('user')} control={<input className="control" name="name" autoComplete="username" required />} />
      <Field label={t('password')} control={<input className="control" type="password" name="password" autoComplete="current-password" required />} />
      {state === 'error' && <p role="alert">{t('signError')}</p>}
      <Button type="submit" intent="primary" label={t('signin')} busy={state === 'busy'} />
    </form>
  )
}

export function Simulation() {
  const { t } = useTranslation('simulation')
  const cache = useQueryClient()
  const key = ['session']
  const session = useQuery({
    queryKey: key,
    queryFn: async ({ signal }) => {
      const result = await request('currentUser', {}, signal)
      if (result.kind === 'rejected' && result.status === 401) return null
      if (result.kind !== 'success') throw new Error('session')
      return result.data
    },
  })
  const [error, setError] = useState(false)
  if (session.isPending) return <p role="status">{t('app:loading')}</p>
  if (session.isError) return <Button label={t('retry')} intent="secondary" onClick={() => void session.refetch()} />
  const user = session.data
  if (!user) return <Login enter={actor => cache.setQueryData(key, actor)} />
  const admin = user.actions.includes('diagnose')
  const scopes = user.delegated_actions ?? []
  return (
    <div className="grid gap-6" key={user.id + '/' + user.authority_revision}>
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="page-title">{t('title')}</h1>
          <p className="text-secondary">{user.display_name} · #{user.id} · {t('sandbox')}</p>
        </div>
        <div className="flex flex-wrap gap-3">
          <Button intent="secondary" label={t('refresh')} onClick={() => void cache.invalidateQueries()} />
          <Button intent="secondary" label={t('signout')} onClick={async () => {
            try {
              await api('endSession', {})
              await cache.cancelQueries()
              cache.removeQueries({ predicate: query => query.queryKey[0] !== 'session' })
              cache.setQueryData(key, null)
            } catch { setError(true) }
          }} />
        </div>
      </header>
      {error && <p role="alert">{t('unknown')}</p>}
      {admin && <Administration user={user} />}
      {!admin && scopes.includes('read_reviews') && <Inspection editable={scopes.includes('review')} />}
      {(admin || scopes.includes('read_settings')) && (
        <SiteTitle owner={user.id} editable={admin || scopes.includes('settings')} />
      )}
      <Workspace user={user} />
    </div>
  )
}
