import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Stores() {
  const { t } = useTranslation('settings')
  const stores = useRead('listImageStores', {})
  const activate = useMutation({
    mutationFn: (body: Schema['StoreChange']) => api('setImageStore', {
      header: { 'Idempotency-Key': crypto.randomUUID() }, body,
    }),
    onSettled: () => stores.refetch(),
  })
  const check = useMutation({ mutationFn: () => api('checkImageStore', {}) })
  return <section className="panel grid min-w-0 gap-4">
    <h2 className="text-lg font-semibold">{t('stores')}</h2>
    <p className="text-sm text-secondary">{t('storageNote')}</p>
    <RequestStatus state={stores} />
    {stores.data?.map(s => <div key={s.id} className="flex min-w-0 flex-wrap items-center justify-between gap-2 border-t border-subtle pt-3">
      <span className="min-w-0 break-all">{s.name} · {s.retention_hours} h · {t('objects')} {s.objects}</span>
      {s.active ? <strong>{t('active')}</strong> : <Button intent="secondary" disabled={activate.isPending} label={t('activate')}
        onClick={() => activate.mutate({ action: 'activate', id: s.id })} />}
    </div>)}
    <Button intent="secondary" label={t('check')} busy={check.isPending} onClick={() => check.mutate()} />
    <RequestStatus state={check} />
    {check.isSuccess && <p role="status">{t('ok')}</p>}
    <form className="grid gap-3 border-t border-subtle pt-3" onSubmit={event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      activate.mutate({ action: 'create', name: String(form.get('name')), retention_hours: Number(form.get('hours')) })
    }}>
      <Field label={t('name')} control={<input required className="control" name="name" maxLength={128} />} />
      <Field label={t('hours')} control={<input required type="number" className="control" name="hours" min="1" max="720" defaultValue="24" />} />
      <Button intent="primary" type="submit" busy={activate.isPending} label={t('create')} />
      <RequestStatus state={activate} />
    </form>
  </section>
}
