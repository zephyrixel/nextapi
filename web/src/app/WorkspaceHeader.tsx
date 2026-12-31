import { useMutation } from '@tanstack/react-query'
import { ArrowLeftRight, Bell, CircleUserRound, LogOut, Shield, User } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'
import { api } from '@/api/http'
import { useRead } from '@/api/useRead'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel,
  DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/shared/ui/primitives/dropdown-menu'
import { Brand } from './layouts'
import { MobileNavigation } from './MobileNavigation'
import { PreferenceControls } from './Preferences'
import { page } from './route-table'
import type { Workspace } from './workspaces'

function Messages() {
  const { t } = useTranslation('workspace')
  const [open, setOpen] = useState(false)
  const messages = useRead('announcements', {}, open)
  return (
    <DropdownMenu open={open} onOpenChange={setOpen}>
      <DropdownMenuTrigger className="tool-button" aria-label={t('messages')}>
        <Bell aria-hidden="true" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-64 max-w-[90vw]">
        <DropdownMenuLabel>{t('messages')}</DropdownMenuLabel>
        {messages.data?.items.length ? messages.data.items.slice(0, 5).map(item => (
          <DropdownMenuItem key={item.id} asChild>
            <Link to="/dashboard">{item.title}</Link>
          </DropdownMenuItem>
        )) : (
          <p className="p-2 text-sm text-muted-foreground" role="status">
            {t(messages.isPending ? 'app:loading' : messages.isError ? 'app:unavailable' : 'app:empty')}
          </p>
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild><Link to="/dashboard">{t('pages.workspace')}</Link></DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

function PersonalMenu({ name }: { name: string }) {
  const { t } = useTranslation('workspace')
  const navigate = useNavigate()
  const logout = useMutation({
    mutationFn: () => api('endSession', {}),
    onSuccess: () => navigate('/login', { replace: true }),
  })
  return (
    <DropdownMenu>
      <DropdownMenuTrigger className="tool-button" aria-label={t('personalMenu')}>
        <CircleUserRound aria-hidden="true" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-56 max-w-[90vw]">
        <DropdownMenuLabel className="truncate">{name}</DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to={page('profile').path}><User aria-hidden="true" />{t('pages.profile')}</Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild>
          <Link to={page('security').path}><Shield aria-hidden="true" />{t('pages.security')}</Link>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          disabled={logout.isPending}
          onSelect={event => { event.preventDefault(); logout.mutate() }}
        >
          <LogOut aria-hidden="true" />{t('signOut')}
        </DropdownMenuItem>
        {logout.isError && <p className="p-2 text-sm text-destructive" role="alert">{t('app:unavailable')}</p>}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

interface HeaderProps {
  area: Workspace
  name: string
  otherArea: string | undefined
  breadcrumbs: ReactNode
  children: ReactNode
}

export function WorkspaceHeader({ area, name, otherArea, breadcrumbs, children }: HeaderProps) {
  const { t } = useTranslation('workspace')
  const currentTitle = t(area === 'admin' ? 'adminArea' : 'userArea')
  const nextTitle = t(area === 'admin' ? 'userArea' : 'adminArea')
  const switcher = otherArea && (
    <Link className="nav-link" to={otherArea} title={t('workspaceSwitch')}>
      <ArrowLeftRight aria-hidden="true" className="size-4" />{nextTitle}
    </Link>
  )
  return (
    <header className="app-header workspace-header">
      <div className="header-inner max-w-none gap-x-0 max-sm:px-1">
        <div className="flex items-center sm:gap-3">
          <MobileNavigation className="xl:hidden">
            {switcher}
            {children}
          </MobileNavigation>
          <Brand compact />
          <span className="hidden border-l pl-3 text-sm font-medium md:inline">{currentTitle}</span>
          <div className="hidden border-l pl-3 xl:block">{breadcrumbs}</div>
        </div>
        <div className="flex items-center">
          {switcher && <div className="hidden xl:block">{switcher}</div>}
          <Messages />
          <PreferenceControls withDensity />
          <PersonalMenu name={name} />
        </div>
      </div>
    </header>
  )
}
