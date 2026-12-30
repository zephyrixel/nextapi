import { useEffect, useState } from 'react'
import { useMutation } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { api, type Output, type Schema } from '@/api/http'
import { Clock, Command, Records } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'

interface Props {
  accounts: Schema['AccountView'][]
  selected: ReadonlyMap<string, string>
  clear: () => void
  done: (rows: Output<'changeAccounts'>) => void
}

export default function Batch({ accounts, selected, clear, done }: Props) {
  const { t } = useTranslation('accounts')
  const [capacity, setCapacity] = useState('')
  const [enabled, setEnabled] = useState('')
  const [expired, setExpired] = useState(false)
  const [refreshed, setRefreshed] = useState<Output<'refreshAccounts'>>([])
  const items = Array.from(selected, ([id, revision]) => ({ id, revision }))
  const ids = [...selected.keys()]
  const targets = accounts.filter(a => selected.has(a.id))
  const stale = targets.length !== selected.size || targets.some(a => a.revision !== selected.get(a.id))
  const canRefresh = ids.length <= 16 && targets.every(a => a.configured && a.access_mode === 'oauth')
  const preview = useMutation({
    gcTime: 0,
    mutationFn: async (changes: Schema['AccountPatch']) => {
      const plan = await api('previewAccounts', { body: { selection: { kind: 'explicit', items }, changes } })
      return { plan, changes }
    },
  })
  const proposal = preview.data
  useEffect(() => {
    if (!proposal) return
    const timer = window.setTimeout(() => setExpired(true), Date.parse(proposal.plan.expires_at) - Date.now())
    return () => window.clearTimeout(timer)
  }, [proposal])
  return <div className="grid min-w-0 grid-cols-1 gap-3 border-b pb-4">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <strong role="status">{t('selected', { count: selected.size })}</strong>
      <Button intent="secondary" label={t('clear')} onClick={clear} />
    </div>
    {stale ? <p role="alert">{t('stale')}</p> : <>
      <form onChange={() => { preview.reset(); setExpired(false) }} onSubmit={event => {
        event.preventDefault()
        if (!(capacity || enabled) || preview.isPending || stale || selected.size < 1 || selected.size > 100) return
        setExpired(false)
        preview.mutate({ ...capacity && { capacity: Number(capacity) }, ...enabled && { enabled: enabled === 'true' } })
      }}>
        <fieldset disabled={preview.isPending} className="grid min-w-0 items-end gap-3 md:grid-cols-[1fr_1fr_auto]">
          <Field label={t('state')} control={<select className="control" value={enabled} onChange={e => setEnabled(e.target.value)}>
            <option value="">{t('unchanged')}</option><option value="true">{t('active')}</option><option value="false">{t('paused')}</option>
          </select>} />
          <Field label={t('capacity')} control={<Input type="number" value={capacity} min={1} onChange={e => setCapacity(e.target.value)} placeholder={t('unchanged')} />} />
          <Button type="submit" label={t('preview', { count: selected.size })} intent="secondary" disabled={!capacity && !enabled} />
        </fieldset>
      </form>
      {!capacity && !enabled && <p className="text-sm text-muted-foreground">{t('emptyChange')}</p>}
      <RequestStatus state={preview} />
      {expired && <p role="alert">{t('expired')}</p>}
      {proposal && !expired && <>
        <p role="status">{t('plan', { count: proposal.plan.affected })} · {t('expires')} <Clock value={proposal.plan.expires_at} /></p>
        <p className="text-sm">{t('state')} · {enabled ? t(enabled === 'true' ? 'active' : 'paused') : t('unchanged')}
          {' / '}{t('capacity')} · {capacity || t('unchanged')}</p>
        <Command key={proposal.plan.snapshot} op="changeAccounts" action="batch" label={t('apply')} invalidate={['listAccounts', 'getAccount']}
          params={(_, header) => Date.parse(proposal.plan.expires_at) > Date.now() ? { header, body: {
            changes: proposal.changes, snapshot: proposal.plan.snapshot, revision: proposal.plan.revision,
          } } : null} onConflict={() => preview.reset()} onDone={done} confirm={t('verify', { ids: ids.join(', ') })} />
      </>}
      {canRefresh ? <Command op="refreshAccounts" repeatable label={t('refreshBatch')} params={() => ({ body: { account_ids: ids } })}
        invalidate={['authorizationStatus', 'accountMonitor']} onDone={setRefreshed} confirm={t('refreshBatch') + ' · ' + ids.join(', ')} />
        : <p className="text-sm text-muted-foreground">{t('refreshLimit')}</p>}
    </>}
    {refreshed.length > 0 && <Records caption={t('refreshBatch')} rows={refreshed} getRowId={r => r.account_id} columns={[
      { header: t('name'), accessorKey: 'account_id' },
      { header: t('state'), accessorFn: r => r.outcome === 'checked' ? r.health.status : r.error },
    ]} />}
  </div>
}
