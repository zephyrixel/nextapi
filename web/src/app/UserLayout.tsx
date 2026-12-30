import { WorkspaceLayout } from './WorkspaceLayout'
export { loadMember as loader } from './session'

export function Component() {
  return <WorkspaceLayout area="user" />
}
