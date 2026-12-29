import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { ActionForm, Input, intent } from './shared'

export function BatchCapacity({ accounts, refresh }: { accounts: Schema['AccountView'][]; refresh: () => Promise<unknown> }) {
  const { t } = useTranslation('simulation')
  const [preview, setPreview] = useState<{ command: Schema['BatchCommand']; count: number; header: ReturnType<typeof intent> }>()
  if (preview) return (
    <ActionForm key="apply" label={t('applyBatch')} submit={async () => {
      await api('changeAccounts', { body: preview.command, header: preview.header })
      setPreview(undefined)
      await refresh()
    }}>
      <p role="status">{t('affected')} {preview.count} · {t('capacity')} {preview.command.changes.capacity}</p>
      <Button label={t('back')} intent="secondary" onClick={() => setPreview(undefined)} />
    </ActionForm>
  )
  return (
    <ActionForm key="preview" label={t('previewBatch')} submit={async data => {
      const changes = { capacity: Number(data.get('batchCapacity')) }
      const items = accounts.map(({ id, revision }) => ({ id, revision }))
      const { snapshot, revision, affected } = await api('previewAccounts', {
        body: { changes, selection: { kind: 'explicit', items } },
      })
      setPreview({ command: { snapshot, revision, changes }, count: affected, header: intent() })
    }}>
      <Input name="batchCapacity" initial="4" numeric />
    </ActionForm>
  )
}
