import { lazy, Suspense, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Choices, PageHeader, useMember } from '@/features/ops/admin'
import { DraftGuard, useDraft } from './DraftGuard'
import { SectionEditor } from './SectionEditor'
import type { SettingSection } from './types'

const Announcements = lazy(() => import('./Announcements'))
const Templates = lazy(() => import('./Templates'))
const Stores = lazy(() => import('./Stores'))
const Domain = lazy(() => import('./Domain'))
const Moderation = lazy(() => import('./Moderation'))

export function Settings() {
  const { t } = useTranslation('settings')
  const { section } = useParams()
  const { admin, can, member } = useMember()
  if (section !== 'site' && section !== 'billing' && section !== 'gateway') return <PageHeader title={t('app:notFound')} />
  if (!admin && !(can('read_settings') && member?.setting_sections?.includes(section))) {
    return <PageHeader title={t('workspace:forbidden')} />
  }
  return <DraftGuard key={section}>
    <SettingsPage section={section} admin={admin} writable={can('settings')} />
  </DraftGuard>
}

function SettingsPage({ section, admin, writable }: { section: SettingSection; admin: boolean; writable: boolean }) {
  const { t } = useTranslation('settings')
  const [tab, setTab] = useState('general')
  const { leave } = useDraft()
  const tools = !admin ? [] : section === 'site' ? ['announcements', 'templates', 'domain', 'stores'] : section === 'gateway' ? ['moderation'] : []
  return <>
    <PageHeader title={t('heading', { section: t('workspace:sections.' + section) })} description={t('scope')} />
    {tools.length > 0 && <Choices label={t('title')} value={tab}
      options={['general', ...tools].map(key => [key, t(key)] as const)} onChange={next => { if (next !== tab) leave(() => setTab(next)) }} />}
    <Suspense fallback={t('app:loading')}>
      {tab === 'general' && <SectionEditor section={section} writable={writable} />}
      {admin && section === 'site' && <>
        {tab === 'announcements' && <Announcements />}
        {tab === 'templates' && <Templates />}
        {tab === 'domain' && <Domain />}
        {tab === 'stores' && <Stores />}
      </>}
      {admin && section === 'gateway' && tab === 'moderation' && <Moderation />}
    </Suspense>
  </>
}
