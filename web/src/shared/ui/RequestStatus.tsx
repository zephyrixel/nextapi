import { useTranslation } from 'react-i18next'
import { Notice } from './Notice'

export function RequestStatus({ state }: { state: { isPending: boolean; isError: boolean; error: unknown } }) {
  const { t } = useTranslation('app')
  if (state.isError) {
    const stale = state.error instanceof Error && state.error.message === 'revision_mismatch'
    return <Notice kind="danger" title={t(stale ? 'stale' : 'unavailable')} />
  }
  return state.isPending ? <p role="status">{t('loading')}</p> : null
}
