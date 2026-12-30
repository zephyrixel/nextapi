import { useTranslation } from 'react-i18next'
import { Link, useLoaderData, useParams } from 'react-router'
import { NotFound } from './boundaries'
import { PageContent, usePage } from './layouts'
import { loadMember, SessionBoundary } from './session'
import { WorkspaceHeader } from './WorkspaceHeader'
import { Breadcrumbs, WorkspaceNav } from './WorkspaceNav'
import { canRead, destinations, type Workspace } from './workspaces'

export function WorkspaceLayout({ area }: { area: Workspace }) {
  const { t } = useTranslation()
  const member = useLoaderData<typeof loadMember>()
  const current = usePage()
  const { section } = useParams()
  if (!current) return <NotFound />
  const links = destinations(area, member)
  const adminHome = (area === 'admin' ? links : destinations('admin', member))[0]?.path
  const otherArea = adminHome && (area === 'admin' ? '/dashboard' : adminHome)
  return (
    <SessionBoundary member={member}>
      <WorkspaceHeader area={area} name={member.display_name} otherArea={otherArea}>
        <WorkspaceNav links={links} current={current} />
      </WorkspaceHeader>
      <div className="xl:grid xl:grid-cols-[14.5rem_minmax(0,1fr)]">
        <aside className="workspace-sidebar">
          <WorkspaceNav links={links} current={current} />
        </aside>
        {canRead(member, current, section) ? (
          <PageContent><Breadcrumbs links={links} current={current} /></PageContent>
        ) : (
          <main id="main" tabIndex={-1} className="page-grid">
            <h1 className="page-title">{t('workspace:forbidden')}</h1>
            <Link to="/dashboard">{t('backToWorkspace')}</Link>
          </main>
        )}
      </div>
    </SessionBoundary>
  )
}
