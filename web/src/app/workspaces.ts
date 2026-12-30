import { generatePath } from 'react-router'
import type { Group, RouteSpec, Section } from './navigation'
import { adminPages, page, userPages } from './route-table'
import type { Member } from './session'

export type Workspace = 'user' | 'admin'
export interface Destination {
  route: RouteSpec
  group: Group
  path: string
  titleKey: RouteSpec['handle']['titleKey'] | `sections.${Section}`
}

const sections: readonly Section[] = ['site', 'billing', 'gateway']

// These actions are exclusive to admins in access::console::actions.
// In particular, neither "list" nor a batch delegation grants directory access.
export function isAdministrator(member: Member) {
  return member.actions.includes('publish') || member.actions.includes('audit')
}

export function canRead(member: Member, route: RouteSpec, section?: string): boolean {
  if (route.handle.layout !== 'admin' || isAdministrator(member)) return true
  const capability = route.handle.visibility
  if (!capability || !Array.isArray(member.delegated_actions) || !member.delegated_actions.includes(capability)) return false
  switch (capability) {
    case 'read_orders': return Boolean(member.order_instance_ids?.length)
    case 'read_reviews': return Boolean(member.review_group_ids?.length)
    case 'reconcile': return Boolean(member.reconciliation_owner_ids?.length)
    case 'read_settings': return !!section && sections.some(known => known === section && member.setting_sections?.includes(known))
    default: return false
  }
}

export function destinations(area: Workspace, member: Member): Destination[] {
  const links: Destination[] = []
  for (const route of area === 'admin' ? adminPages : userPages) {
    const { group, titleKey } = route.handle
    if (!group || group === 'public') continue
    if (route.id === 'settings') {
      for (const section of sections) {
        if (canRead(member, route, section)) {
          links.push({ route, group, path: generatePath(route.path, { section }), titleKey: `sections.${section}` })
        }
      }
    } else if (canRead(member, route)) {
      links.push({ route, group, path: route.path, titleKey })
      if (route.id === 'workspace') {
        const models = page('models')
        links.push({ route: models, group, path: models.path, titleKey: models.handle.titleKey })
      }
    }
  }
  return links
}
