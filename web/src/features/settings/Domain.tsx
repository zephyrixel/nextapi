import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Details, ReadState, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export default function Domain() {
  const { t } = useTranslation('settings')
  const [domain, setDomain] = useState('')
  const query = useResource('emailDomain', { path: { domain } }, !!domain)
  return <Section title={t('domain')}>
    <form className="flex flex-wrap items-end gap-3" onChange={() => setDomain('')} onSubmit={e => {
      e.preventDefault()
      setDomain(String(new FormData(e.currentTarget).get('domain')).toLowerCase().trim())
    }}>
      <Field label={t('domain')} control={<Input name="domain" required autoCapitalize="none" pattern="[a-zA-Z0-9.\-]+" />} />
      <Button intent="primary" type="submit" label={t('domainCheck')} />
    </form>
    {domain && <ReadState query={query} />}
    {query.data && <Details items={[[t('allowed'), t(query.data.allowed ? 'on' : 'off')],
      [t('users'), query.data.users], [t('domainLimit'), query.data.limit]]} />}
  </Section>
}
