import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { access, isRecord } from './access'
import { Confirm } from './Confirm'

async function mailboxes(signal: AbortSignal) {
  const data = await access('me/notifications', { signal })
  if (!Array.isArray(data)) throw new Error('invalid')
  return data.map((item: unknown) => {
    if (!isRecord(item) || typeof item.id !== 'string' || typeof item.address !== 'string'
      || typeof item.enabled !== 'boolean' || typeof item.unsubscribed !== 'boolean') throw new Error('invalid')
    return { id: item.id, address: item.address, enabled: item.enabled, unsubscribed: item.unsubscribed }
  })
}

export function Notifications() {
  const { t } = useTranslation('auth')
  const [address, setAddress] = useState('')
  const list = useQuery({ queryKey: ['notifications'], queryFn: ({ signal }) => mailboxes(signal), gcTime: 0 })
  const edit = useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled?: boolean }) =>
      access('me/notifications/' + encodeURIComponent(id), { method: enabled === undefined ? 'DELETE' : 'PUT', body: enabled }),
    onSettled: () => list.refetch(),
  })
  const verify = useMutation({
    mutationFn: (body: { address: string; code?: string }) => access('me/notifications', { method: 'POST', body }),
    onSuccess: (_, body) => {
      setAddress(body.code ? '' : body.address)
      if (body.code) void list.refetch()
    },
    gcTime: 0, retry: false,
  })
  const busy = edit.isPending || verify.isPending
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('noticeMail')}</h2>
    <p className="text-sm text-muted-foreground">{t('noticeHelp')}</p>
    <RequestStatus state={list} />
    {list.isError && <Button intent="secondary" label={t('retry')} onClick={() => void list.refetch()} />}
    {list.isSuccess && list.data.map(item => <div key={item.id} className="grid gap-2 border-b pb-3">
      <p>{item.address}</p>
      <div className="flex flex-wrap gap-2">
        {item.unsubscribed
          ? <Button intent="secondary" disabled={busy} label={t('verifyAgain')} onClick={() => verify.mutate({ address: item.address })} />
          : <Button intent="secondary" disabled={busy} label={t(item.enabled ? 'pauseMail' : 'resumeMail')}
              onClick={() => edit.mutate({ id: item.id, enabled: !item.enabled })} />}
        <Confirm label={t('removeItem')} description={t('removeMail', { address: item.address })}
          busy={busy} onConfirm={() => edit.mutate({ id: item.id })} />
      </div>
    </div>)}
    <RequestStatus state={edit} />
    {list.isSuccess && <form key={address} className="grid gap-3" onSubmit={event => {
      event.preventDefault()
      if (busy) return
      const data = new FormData(event.currentTarget)
      verify.mutate(address ? { address, code: String(data.get('code')).trim() } : { address: String(data.get('address')) })
    }}>
      {address ? <Field label={t('confirmNotice', { address })} control={<Input name="code" autoComplete="one-time-code" required />} />
        : <Field label={t('email')} control={<Input type="email" name="address" autoComplete="email" required />} />}
      <Button type="submit" intent="secondary" disabled={busy} busy={verify.isPending} label={t(address ? 'verifyNotice' : 'sendNotice')} />
      {address && <Button intent="secondary" label={t('changeAddress')} disabled={busy}
        onClick={() => { setAddress(''); verify.reset() }} />}
      <RequestStatus state={verify} />
    </form>}
  </section>
}
