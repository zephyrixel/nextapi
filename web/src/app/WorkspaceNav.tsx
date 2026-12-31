import {
  Activity, BadgeDollarSign, BellRing, BookOpenCheck, Boxes, Cable, CalendarDays,
  ChartNoAxesCombined, ChevronRight, CircleDollarSign, CircleGauge, CreditCard,
  Gift, Globe, Images, KeyRound, LayoutDashboard, ListChecks, MessagesSquare,
  Network, Plug, ReceiptText, Route, ScrollText, Server, Settings2, ShieldCheck,
  ShoppingBag, Ticket, UserRound, Users, Wallet, Waypoints, type LucideIcon,
} from 'lucide-react'
import { useLayoutEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useParams } from 'react-router'
import type { Group, PageId, RouteSpec } from './navigation'
import { page } from './route-table'
import type { Destination } from './workspaces'

const icons: Partial<Record<PageId, LucideIcon>> = {
  workspace: LayoutDashboard, models: Boxes, keys: KeyRound, chat: MessagesSquare,
  jobs: Images, usage: ChartNoAxesCombined, wallet: Wallet, subscriptions: CalendarDays,
  products: ShoppingBag, redeem: Gift, referrals: BadgeDollarSign, profile: UserRound,
  security: ShieldCheck, delegations: Plug, operations: CircleGauge, adminUsage: Activity,
  channelHealth: Network, alerts: BellRing, audit: ScrollText, accounts: Server,
  proxies: Globe, groups: Waypoints, channels: Cable, pricing: CircleDollarSign,
  adminUsers: Users, adminSubscriptions: BookOpenCheck, adminOrders: ReceiptText,
  reviews: ListChecks, billing: CreditCard, vouchers: Ticket, settings: Settings2,
}

interface NavigationProps {
  links: Destination[]
  current: RouteSpec
}

export function WorkspaceNav({ links, current }: NavigationProps) {
  const { t } = useTranslation('workspace')
  const { pathname } = useLocation()
  const nav = useRef<HTMLElement>(null)
  useLayoutEffect(() => {
    const list = nav.current
    const viewport = list?.parentElement
    const active = list?.querySelector('a[aria-current="page"], a[data-active]')
    if (!viewport || !active) return
    // Scrolling the link into view would also move the workspace behind a sheet.
    const reveal = () => {
      const bounds = viewport.getBoundingClientRect()
      const item = active.getBoundingClientRect()
      if (item.top < bounds.top) viewport.scrollTop += item.top - bounds.top
      else if (item.bottom > bounds.bottom) viewport.scrollTop += item.bottom - bounds.bottom
    }
    const observer = new ResizeObserver(reveal)
    observer.observe(viewport)
    observer.observe(list)
    reveal()
    return () => observer.disconnect()
  }, [pathname, links])
  const groups = new Map<Group, Destination[]>()
  for (const link of links) {
    const group = groups.get(link.group) ?? []
    group.push(link)
    groups.set(link.group, group)
  }

  return (
    <nav ref={nav} aria-label={t('app:navigation')} className="grid gap-5">
      {Array.from(groups, ([group, items]) => (
        <div key={group}>
          <h2 className="mb-1 px-3 text-xs font-medium text-muted-foreground">{t(`groups.${group}`)}</h2>
          <ul className="grid gap-0.5">
            {items.map(({ route, path, titleKey }) => {
              const Icon = icons[route.id] ?? Route
              return (
                <li key={path}>
                  <Link
                    className="nav-link"
                    to={path}
                    state={route.id === 'models' ? { fromWorkspace: current.handle.parent ?? current.id } : null}
                    aria-current={pathname === path ? 'page' : undefined}
                    data-active={current.handle.parent === route.id ? '' : undefined}
                  >
                    <Icon className="size-[1.125rem] shrink-0" aria-hidden="true" />
                    {t(titleKey)}
                  </Link>
                </li>
              )
            })}
          </ul>
        </div>
      ))}
    </nav>
  )
}

export function Breadcrumbs({ links, current }: NavigationProps) {
  const { t } = useTranslation('workspace')
  const { pathname } = useLocation()
  const { id } = useParams()
  const parent = current.handle.parent && page(current.handle.parent)
  const destination = links.find(link => link.path === pathname)
  const ancestor = parent && links.find(link => link.route.id === parent.id)
  const group = destination?.group ?? ancestor?.group
  const showParent = parent && (ancestor || parent.handle.layout === 'user')
  return (
    <nav aria-label={t('breadcrumb')} className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
      {group && <><span>{t(`groups.${group}`)}</span><ChevronRight aria-hidden="true" className="size-4" /></>}
      {showParent && (
        <>
          <Link to={parent.path.replace(':id', encodeURIComponent(id ?? ''))}>{t(parent.handle.titleKey)}</Link>
          <ChevronRight aria-hidden="true" className="size-4" />
        </>
      )}
      <span aria-current="page" className="text-foreground">{t(destination?.titleKey ?? current.handle.titleKey)}</span>
    </nav>
  )
}
