import type { SectionSpec, SettingSections } from './types'

export function SectionEditor<S extends keyof SettingSections>(_props: {
  spec: SectionSpec<S>
  draft: SettingSections[S]
}) {
  return null
}
