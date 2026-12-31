import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Command, ReadState, Section, useResource } from './admin'
import { AuditHistory } from './AuditHistory'
import { ComplianceNotice } from './ComplianceNotice'

export function AuditLog() {
  const { t } = useTranslation('ops')
  return (
    <div className="grid min-w-0 grid-cols-1 gap-5">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="page-title">{t('audit')}</h1>
        <Link className="underline" to="/admin/ops">{t('ingress')}</Link>
      </header>
      <ComplianceNotice />
      <AuditRetention />
      <AuditHistory />
    </div>
  )
}

function AuditRetention() {
  const { t } = useTranslation('ops')
  const policy = useResource('auditPolicy', {})
  const current = policy.data
  return <Section title={t('auditRetention')}>
    <ReadState query={policy} />
    {current && <Command op="saveAuditPolicy" action="audit_retention" label={t('save')} repeatable
      invalidate={['auditPolicy', 'listAudit']}
      confirm={f => f.get('retention_days')
        ? t('expireAudit', { days: f.get('retention_days') })
        : t('stopAuditExpiry')}
      params={(f, header) => ({ header, body: {
        revision: current.revision, retention_days: Number(f.get('retention_days')) || null,
      } })}>
      <p>{current.retention_days === null ? t('keepAudit') : t('keepAuditDays', { days: current.retention_days })}</p>
      <Field label={t('retention')} hint={t('auditRetentionHint')} control={
        <Input key={current.revision} type="number" name="retention_days" min={30} max={3650}
          defaultValue={current.retention_days ?? ''} />
      } />
    </Command>}
  </Section>
}
