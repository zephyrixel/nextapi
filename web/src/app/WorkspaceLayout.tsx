import { useTranslation } from 'react-i18next'
import { Link, useLoaderData, useParams } from 'react-router'
import { NotFound } from './boundaries'
import { PageContent, usePage } from './layouts'
import { loadMember, SessionBoundary } from './session'
import { WorkspaceHeader } from './WorkspaceHeader'
import { Breadcrumbs, WorkspaceNav } from './WorkspaceNav'
import { canRead, destinations, isAdministrator, type Workspace } from './workspaces'

export function WorkspaceLayout({ area }: { area: Workspace }) {
  const { t } = useTranslation()
  const member = useLoaderData<typeof loadMember>()
  const current = usePage()
  const { section } = useParams()
  if (!current) return <NotFound />
  const links = destinations(area, member)
  const adminHome = (area === 'admin' ? links : destinations('admin', member))[0]?.path
  const otherArea = adminHome && (area === 'admin' ? '/dashboard' : adminHome)
  const readable = canRead(member, current, section)
  // The current settings component always mounts site, store and template queries.
  const scopedSettings = current.id === 'settings' && !isAdministrator(member)
  return (
    <SessionBoundary member={member}>
      <WorkspaceHeader area={area} name={member.display_name} otherArea={otherArea}>
        <WorkspaceNav links={links} current={current} />
      </WorkspaceHeader>
      <div className="xl:grid xl:grid-cols-[14.5rem_minmax(0,1fr)]">
        <aside className="workspace-sidebar">
          <WorkspaceNav links={links} current={current} />
        </aside>
        {readable && !scopedSettings ? (
          <PageContent><Breadcrumbs links={links} current={current} /></PageContent>
        ) : (
          <main id="main" tabIndex={-1} className="page-grid">
            <h1 className="page-title">{t(readable ? current.handle.titleKey : 'workspace:forbidden')}</h1>
            {readable && <p className="text-muted-foreground">{t('workspace:limitedSettings')}</p>}
            <Link to="/dashboard">{t('backToWorkspace')}</Link>
          </main>
        )}
      </div>
    </SessionBoundary>
  )
}
