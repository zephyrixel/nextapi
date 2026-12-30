import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { AuditHistory } from './AuditHistory'
import { ComplianceNotice } from './ComplianceNotice'

export function AuditLog() {
  const { t } = useTranslation('ops')
  return (
    <div className="mx-auto grid max-w-3xl grid-cols-1 gap-5">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="page-title">{t('audit')}</h1>
        <Link className="text-action underline" to="/admin/ops">{t('ingress')}</Link>
      </header>
      <ComplianceNotice />
      <AuditHistory />
    </div>
  )
}
