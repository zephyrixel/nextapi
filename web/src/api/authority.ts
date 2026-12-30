import type { Output } from './http'

// These actions are exclusive to admins in access::console::actions.
// In particular, neither "list" nor a batch delegation grants directory access.
export function isAdministrator(member: Output<'currentUser'>) {
  return member.actions.includes('publish') || member.actions.includes('audit')
}
