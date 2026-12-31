import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { ListDetail, Clock, Command, PageHeader, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function ProxyList() {
  const { t } = useTranslation('accounts')
  const directory = useResource('proxyDirectory', {})
  const [editing, setEditing] = useState('')
  const route = directory.data?.routes.find(row => row.id === editing)
  const close = () => setEditing('')
  return <>
    <PageHeader description={t('proxyHint')} action={<Button label={t('addProxy')} intent="primary"
      disabled={!directory.data?.transports.length} onClick={() => setEditing('new')} />} />
    <ReadState query={directory} />
    {directory.data && <>
      <ListDetail title={route?.name ?? t('addProxy')} onClose={close} list={<>
        <Records caption={t('proxy')} rows={directory.data.routes} getRowId={r => r.id ?? r.name} columns={[
          { header: t('proxyName'), cell: ({ row: { original: r } }) => r.id && r.revision
            ? <button type="button" className="min-h-row underline" onClick={() => setEditing(r.id ?? '')}>{r.name}</button> : r.name },
          { header: t('transport'), accessorKey: 'transport' }, { header: t('fallback'), accessorFn: r => r.fallback ?? '—' },
          { header: t('expires'), cell: ({ row }) => <Clock value={row.original.expires_at} /> },
        ]} />
      </>}>
        {(editing === 'new' || route) && <Section title={route?.name ?? t('addProxy')}>
          <ProxyEditor key={editing} transports={directory.data.transports} route={route} close={close} />
        </Section>}
      </ListDetail>
      <Records caption={t('transport')} rows={directory.data.transports} getRowId={r => r.name} columns={[
        { header: t('transport'), accessorKey: 'name' }, { header: t('samples'), accessorKey: 'samples' },
        { header: t('success'), accessorKey: 'succeeded' }, { header: 'P95 (ms)', accessorFn: r => r.p95_ms ?? '—' },
        { header: t('references'), accessorFn: r => r.accounts.length },
      ]} />
    </>}
  </>
}

function ProxyEditor({ route, transports, close }: {
  route: Schema['ProxyRoute'] | undefined; transports: Schema['Transport'][]; close: () => void
}) {
  const { t } = useTranslation('accounts')
  const [primary, setPrimary] = useState(route?.transport ?? transports[0]?.name)
  const expires = route?.expires_at ? new Date(route.expires_at) : null
  const until = expires ? new Date(expires.getTime() - expires.getTimezoneOffset() * 60000).toISOString().slice(0,16) : ''
  const { id, revision } = route ?? {}
  return <>
    <Command op="saveProxy" action="save_proxy" label={t('save')} invalidate={['proxyDirectory']} confirm={data => t('saveProxy', { name: data.get('name') })}
      onDone={close} params={(data, header) => {
        const expiry = String(data.get('expires_at'))
        return { header, body: { ...id && revision && { id, revision }, name: String(data.get('name')), transport: String(data.get('transport')),
          fallback: String(data.get('fallback')) || null, expires_at: expiry ? new Date(expiry).toISOString() : null } }
      }}>
      <div className="grid gap-3 sm:grid-cols-2">
        <Field label={t('proxyName')} hint={t('proxyFormat')} control={<Input required name="name" pattern="@[a-zA-Z0-9_\-]{1,39}" defaultValue={route?.name} />} />
        <Field label={t('transport')} control={<select className="control" name="transport" required value={primary} onChange={e => setPrimary(e.target.value)}>
          {transports.map(p => <option key={p.name}>{p.name}</option>)}
        </select>} />
        <Field label={t('fallback')} control={<select className="control" name="fallback" defaultValue={route?.fallback ?? ''}>
          <option value="">—</option>{transports.filter(p => p.name !== primary).map(p => <option key={p.name}>{p.name}</option>)}
        </select>} />
        <Field label={t('localExpiry')} control={<Input type="datetime-local" name="expires_at" defaultValue={until} />} />
      </div>
    </Command>
    {id && revision && <Command op="removeProxy" action="remove_proxy" label={t('remove')} danger confirm={t('removeProxy', { name: route?.name })}
      params={(_, header) => ({ path: { id }, header: { ...header, 'If-Match': `"${revision}"` } })}
      invalidate={['proxyDirectory']} onDone={close} />}
  </>
}
