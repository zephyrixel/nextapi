import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import { access } from './access'

interface Mailbox { id: string; address: string; enabled: boolean; unsubscribed: boolean }

export function Notifications() {
  const { t } = useTranslation('auth')
  const [address, setAddress] = useState('')
  const list = useQuery({ queryKey: ['notifications'], queryFn: () => access<Mailbox[]>('me/notifications'), gcTime: 0 })
  const edit = useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled?: boolean }) =>
      access('me/notifications/' + id, enabled === undefined ? 'DELETE' : 'PUT', enabled),
    onSuccess: () => list.refetch(),
  })
  const verify = useMutation({
    mutationFn: (body: { address: string; code?: string }) => access('me/notifications', 'POST', body),
    onSuccess: (_, body) => {
      setAddress(body.code ? '' : body.address)
      if (body.code) void list.refetch()
    },
    gcTime: 0, retry: false,
  })
  return <section className="grid gap-3 border-t border-control pt-4 [overflow-wrap:anywhere]">
    <h2 className="font-semibold">{t('noticeMail')}</h2>
    <p>{t('noticeHelp')}</p>
    {list.data?.map(item => <div key={item.id} className="grid gap-2">
      <p>{item.address}</p>
      <div className="flex flex-wrap gap-2">
        {item.unsubscribed
          ? <Button intent="secondary" busy={verify.isPending} label={t('verifyAgain')} onClick={() => verify.mutate({ address: item.address })} />
          : <Button intent="secondary" busy={edit.isPending} label={t(item.enabled ? 'pauseMail' : 'resumeMail')}
              onClick={() => edit.mutate({ id: item.id, enabled: !item.enabled })} />}
        <Button intent="danger" disabled={edit.isPending} label={t('removeItem')} onClick={() => edit.mutate({ id: item.id })} />
      </div>
    </div>)}
    <form key={address} className="grid gap-3" onSubmit={event => {
      event.preventDefault()
      const data = new FormData(event.currentTarget)
      verify.mutate(address ? { address, code: String(data.get('code')).trim() } : { address: String(data.get('address')) })
    }}>
      {address ? <label>{t('confirmNotice', { address })}<input className="control" name="code" autoComplete="one-time-code" required /></label>
        : <label>{t('email')}<input className="control" type="email" name="address" autoComplete="email" required /></label>}
      <Button type="submit" intent="secondary" busy={verify.isPending} label={t(address ? 'verifyNotice' : 'sendNotice')} />
      {address && <Button intent="secondary" label={t('changeAddress')} onClick={() => setAddress('')} />}
    </form>
    {(edit.isError || list.isError || verify.isError) && <Notice kind="danger" title={t('failed')} />}
  </section>
}
