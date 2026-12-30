import { matchPath, replace, type LoaderFunctionArgs } from 'react-router'
import { loadMember } from './session'
import { WorkspaceLayout } from './WorkspaceLayout'
import { destinations } from './workspaces'

export async function loader(args: LoaderFunctionArgs) {
  const member = await loadMember(args)
  if (matchPath('/admin', new URL(args.request.url).pathname)) {
    return replace(destinations('admin', member)[0]?.path ?? '/dashboard')
  }
  return member
}

export function Component() {
  return <WorkspaceLayout area="admin" />
}
