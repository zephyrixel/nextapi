import { useTranslation } from 'react-i18next'
import type { ReactNode } from 'react'
import type { Action } from '../api/http'
import type { Session } from '../api/session'
import type { Preferences } from '../shared/theme/types'
import { Notice } from '../shared/ui/Notice'

export interface SessionBoundaryProps {
  session: Session
  actions: readonly Action[]
  children: ReactNode
}

export function SessionBoundary(_props: SessionBoundaryProps) {
  return null
}

export function PreferencesBoundary(_props: { preferences: Preferences; children: ReactNode }) {
  return null
}

export type PageFailure = 'unauthenticated' | 'forbidden' | 'not_found' | 'dependency'

export function RouteLoading() {
  const { t } = useTranslation()
  return <p role="status">{t('loading')}</p>
}

export function RouteError() {
  const { t } = useTranslation()
  return <Notice kind="danger" title={t('unavailable')} />
}

export function NotFound() {
  const { t } = useTranslation()
  return <h2>{t('notFound')}</h2>
}
