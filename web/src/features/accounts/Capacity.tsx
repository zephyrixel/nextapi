import { useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function Capacity({ accounts }: { accounts: Schema['AccountView'][] }) {
  const { t } = useTranslation('accounts')
  const cache = useQueryClient()
  const preview = useMutation({
    mutationFn: async (form: FormData) => {
      const changes = { capacity: Number(form.get('capacity')) }
      const targets = form.getAll('selected')
      const items = accounts.filter(a => targets.includes(a.id)).map(({ id, revision }) => ({ id, revision }))
      const plan = await api('previewAccounts', { body: { changes, selection: { kind: 'explicit', items } } })
      return { plan, changes, intent: crypto.randomUUID() }
    },
  })
  const apply = useMutation({
    mutationFn: async ({ plan, changes, intent }: NonNullable<typeof preview.data>) =>
      api('changeAccounts', { header: { 'Idempotency-Key': intent }, body: { changes, snapshot: plan.snapshot, revision: plan.revision } }),
    onSettled: () => cache.invalidateQueries({ queryKey: ['accounts'] }),
  })
  const [count, setCount] = useState(0)
  const proposal = preview.data
  return <details className="panel min-w-0">
    <summary className="cursor-pointer font-semibold">{t('batch')}</summary>
    <form className="mt-3 grid gap-3" onSubmit={e => {
      e.preventDefault()
      if (proposal) apply.mutate(proposal)
      else preview.mutate(new FormData(e.currentTarget))
    }}>
      <fieldset className="grid min-w-0 gap-3" disabled={preview.isPending || apply.isPending} onChange={e => {
        setCount(e.currentTarget.querySelectorAll('input:checked').length)
        preview.reset()
        apply.reset()
      }}>
        <div className="grid max-h-48 gap-2 overflow-auto sm:grid-cols-2">
          {accounts.map(a => <label className="break-all" key={a.id}>
            <input name="selected" type="checkbox" value={a.id} /> {a.name} · {a.capacity}
          </label>)}
        </div>
        <Field label={t('capacity')} control={<input className="control" name="capacity" type="number" min={1} required />} />
      </fieldset>
      {proposal && <p>{proposal.plan.affected} · {t('capacity')} → {proposal.changes.capacity}</p>}
      <Button label={proposal ? t('apply') : t('preview', { count })} type="submit" intent="secondary"
        busy={apply.isPending || preview.isPending} disabled={!count || count > 100 || apply.isSuccess} />
      <RequestStatus state={preview} />
      <RequestStatus state={apply} />
      {apply.isSuccess && <p role="status">{t('affected', { count: proposal?.plan.affected })}</p>}
    </form>
  </details>
}
