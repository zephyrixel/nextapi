import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useMutation } from '@tanstack/react-query'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

type Campaign = Schema['Promotion']

function Editor({ row, close }: { row: Campaign | undefined; close: () => void }) {
  const { t } = useTranslation('billing')
  const [intent, setIntent] = useState(() => crypto.randomUUID())
  const save = useMutation({
    gcTime: 0,
    mutationFn: async (body: Schema['PromotionInput']) => {
      const header = { 'Idempotency-Key': intent }
      if (!row) return api('createPromotion', { header, body })
      await api('editPromotion', { header: { ...header, 'If-Match': '"' + row.revision + '"' }, path: { id: row.id }, body })
      return null
    },
    onSuccess: data => { if (!data) close() },
  })
  if (save.data) return <div className="panel grid gap-3">
    <p role="status">#{save.data.id} · {t(save.data.delivery ? 'copyNow' : 'alreadyIssued')}</p>
    <code className="select-all break-all">{save.data.delivery}</code>
    <Button label={t('done')} onClick={close} intent="secondary" />
  </div>
  return <form className="panel grid gap-3" onChange={() => setIntent(crypto.randomUUID())} onSubmit={e => {
    e.preventDefault()
    const fields = new FormData(e.currentTarget)
    const value = (name: string) => String(fields.get(name) ?? '').trim()
    save.mutate({ label: value('label'), domain: value('domain') || null,
      reward: { amount: value('reward'), currency: 'USD' }, use_limit: Number(value('limit')),
      starts_at: value('start') + 'Z', ends_at: value('end') + 'Z' })
  }}>
    <fieldset className="grid min-w-0 gap-3 sm:grid-cols-2" disabled={save.isPending}>
      <Field label={t('campaign')} control={<input className="control" name="label" required defaultValue={row?.label} />} />
      <Field label={t('domain')} control={<input className="control" name="domain" defaultValue={row?.domain ?? ''} />} />
      <Field label={t('value')} control={<input className="control" name="reward" required inputMode="decimal" defaultValue={row?.reward} />} />
      <Field label={t('limit')} control={<input className="control" type="number" min={row?.used || 1} name="limit" required defaultValue={row?.use_limit} />} />
      {(['start','end'] as const).map(name => <Field key={name} label={t(name === 'start' ? 'starts' : 'expires') + ' (UTC)'}
        control={<input className="control" type="datetime-local" step="1" name={name} required
          defaultValue={row && new Date(name === 'start' ? row.starts_at : row.ends_at).toISOString().slice(0, 19)} />} />)}
    </fieldset>
    <RequestStatus state={save} />
    <Button label={t(row ? 'saveCampaign' : 'createCampaign')} type="submit" busy={save.isPending} intent="primary" />
    <Button label={t('done')} disabled={save.isPending} onClick={close} intent="secondary" />
  </form>
}

function Uses({ id }: { id: string }) {
  const { t, i18n } = useTranslation('billing')
  const [cursor, setCursor] = useState<string>()
  const uses = useRead('promotionUses', { path: { id }, query: cursor ? { cursor } : {} })
  return <div className="grid gap-2">
    <RequestStatus state={uses} />
    {uses.data?.items.map(u => <p key={u.id}>{t('redeemedBy')} #{u.user_id} · {u.reward} USD · v{u.revision} · #{u.settlement_id} · {new Date(u.used_at).toLocaleString(i18n.language)}</p>)}
    {uses.data?.next_cursor && <Button label={t('next')} intent="secondary" onClick={() => setCursor(uses.data?.next_cursor ?? undefined)} />}
    {cursor && <Button label={t('first')} intent="secondary" onClick={() => setCursor(undefined)} />}
  </div>
}

export function Promotions() {
  const { t, i18n } = useTranslation('billing')
  const [cursor, setCursor] = useState<string>()
  const [editing, edit] = useState<Campaign | null>()
  const list = useRead('listPromotions', { query: cursor ? { cursor } : {} })
  const refresh = () => { edit(undefined); if (cursor) setCursor(undefined); else void list.refetch() }
  const retire = useMutation({
    mutationFn: (row: Campaign) => api('retirePromotion', { path: { id: row.id },
      header: { 'If-Match': '"' + row.revision + '"', 'Idempotency-Key': crypto.randomUUID() } }),
    onSettled: refresh,
  })
  return <section className="grid min-w-0 gap-3">
    <h2 className="page-title">{t('promotions')}</h2>
    {editing !== undefined ? <Editor row={editing ?? undefined} close={refresh} /> :
      <Button label={t('createCampaign')} onClick={() => edit(null)} intent="secondary" />}
    <RequestStatus state={list} />
    <RequestStatus state={retire} />
    {list.data?.items.map(row => <article key={row.id} className="panel grid gap-2 break-words">
      <p>#{row.id} {row.label} · {row.domain ?? '∗'} · {row.reward} USD · {row.used}/{row.use_limit} · {t('campaignState.' + row.state)}</p>
      <p>{new Date(row.starts_at).toLocaleString(i18n.language)} – {new Date(row.ends_at).toLocaleString(i18n.language)}</p>
      {row.used > 0 && <details><summary>{t('uses')}</summary><Uses id={row.id} /></details>}
      {row.state !== 'retired' && editing === undefined && <div className="flex gap-2">
        <Button label={t('editCampaign')} intent="secondary" onClick={() => edit(row)} />
        <Button label={t('revoke')} intent="danger" disabled={retire.isPending}
          onClick={() => { if (confirm(t('confirmRevoke'))) retire.mutate(row) }} />
      </div>}
    </article>)}
    {list.data?.next_cursor && <Button label={t('next')} intent="secondary" onClick={() => setCursor(list.data?.next_cursor ?? undefined)} />}
    {cursor && <Button label={t('first')} intent="secondary" onClick={() => setCursor(undefined)} />}
  </section>
}
