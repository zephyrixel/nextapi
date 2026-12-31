import { useMutation, useQuery } from '@tanstack/react-query'
import { useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { access } from './access'
import { Confirm } from './Confirm'
import { canRegister, devices, register } from './webauthn'

type Device = Awaited<ReturnType<typeof devices>>[number]

function DeviceForm({ device, refresh }: { device?: Device; refresh: () => void }) {
  const { t, i18n } = useTranslation('auth')
  const otp = useRef<HTMLInputElement>(null)
  const change = useMutation({
    mutationFn: async (name: string | null) => {
      const code = otp.current?.value ?? ''
      if (otp.current) otp.current.value = ''
      if (device) return access('me/passkeys/' + encodeURIComponent(device.id), {
        method: name === null ? 'DELETE' : 'PUT', body: name ?? undefined, otp: code,
      })
      if (name) return register(name, code)
    },
    onSuccess: refresh, retry: false, gcTime: 0,
  })
  return <form className="grid min-w-0 gap-3 border-t py-3" onSubmit={event => {
    event.preventDefault()
    const form = event.currentTarget
    if (!change.isPending) change.mutate(String(new FormData(form).get('name')), {
      onSuccess: () => { if (!device) form.reset() },
    })
  }}>
    {device && <p>{device.rp} · {device.matches ? t('thisSite') : t('otherSite')}
      {device.used && ' · ' + formatInstant(device.used, i18n.language)}</p>}
    <Field label={t('deviceName')} control={<Input required name="name" maxLength={128} defaultValue={device?.name} />} />
    <Field label={t('otp')} control={<Input ref={otp} autoComplete="one-time-code" inputMode="numeric" />} />
    <div className="flex flex-wrap gap-2">
      <Button type="submit" busy={change.isPending} intent="secondary" label={t(device ? 'renameDevice' : 'newDevice')} />
      {device && <Confirm label={t('removeItem')} description={t('removeDevice', { name: device.name })}
        busy={change.isPending} onConfirm={() => change.mutate(null)} />}
    </div>
    <RequestStatus state={change} />
  </form>
}

export function Passkeys() {
  const { t } = useTranslation('auth')
  const list = useQuery({ queryKey: ['passkeys'], queryFn: ({ signal }) => devices(signal), gcTime: 0 })
  const refresh = () => void list.refetch()
  return <section className="panel grid min-w-0 content-start gap-3">
    <h2 className="text-lg font-semibold">{t('passkeys')}</h2>
    <RequestStatus state={list} />
    {list.isError && <Button intent="secondary" label={t('retry')} onClick={refresh} />}
    {list.isSuccess && <>
      {list.data.map(device => <DeviceForm key={device.id} device={device} refresh={refresh} />)}
      {canRegister ? <DeviceForm refresh={refresh} /> : <p>{t('deviceUnavailable')}</p>}
    </>}
  </section>
}
