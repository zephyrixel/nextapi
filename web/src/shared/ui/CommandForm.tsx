import { useState, type ReactNode } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Button } from './Button'
import { RequestStatus } from './RequestStatus'

interface CommandProps {
  children: ReactNode
  label: string
  submit: (data: FormData, header: { 'Idempotency-Key': string }) => Promise<unknown>
  confirm?: string
}

// Keep the same operation on a network retry. Editing starts a new intent.
export function CommandForm({ children, label, submit, confirm }: CommandProps) {
  const { t } = useTranslation('app')
  const [intent, setIntent] = useState(() => crypto.randomUUID())
  const command = useMutation({
    gcTime: 0,
    mutationFn: (data: FormData) => submit(data, { 'Idempotency-Key': intent }),
  })
  return <form className="grid min-w-0 gap-3" onChange={() => {
    setIntent(crypto.randomUUID())
    command.reset()
  }} onSubmit={event => {
    event.preventDefault()
    if (command.isPending || command.isSuccess || (confirm && !window.confirm(confirm))) return
    command.mutate(new FormData(event.currentTarget))
  }}>
    <fieldset disabled={command.isPending} className="grid min-w-0 gap-3">{children}</fieldset>
    <Button label={label} intent="primary" type="submit" busy={command.isPending} disabled={command.isSuccess} />
    <RequestStatus state={command} />
    {command.isSuccess && <p role="status">{t('saved')}</p>}
  </form>
}
