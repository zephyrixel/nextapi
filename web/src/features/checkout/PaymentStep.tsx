import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '../../shared/ui/Button'
import { Notice } from '../../shared/ui/Notice'
import type { Method } from './pages'

export default function PaymentStep({ method }: { method: Method }) {
  const { t } = useTranslation('checkout')
  const [confirmed, setConfirmed] = useState(false)
  return confirmed ? (
    <Notice kind="info" title={t('simulated')} />
  ) : (
    <Button intent="primary" label={t('confirm', { method: t(method) })} onClick={() => setConfirmed(true)} />
  )
}
