import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { ListDetail, Clock, Details, ReadState, Records, Section, useResource } from './admin'

export function AuditHistory() {
  const { t } = useTranslation('ops')
  const [limit, setLimit] = useState(50)
  const [before, setBefore] = useState('')
  const [id, setId] = useState('')
  const entries = useResource('listAudit', { query: { limit, ...before && { before } } })
  const detail = useResource('getAudit', { path: { id } }, !!id)
  const event = detail.data
  function page(cursor: string) {
    setBefore(cursor)
    setId('')
  }
  return <Section title={t('history')} action={<Field label={t('pageSize')} control={<select className="control" value={limit}
    onChange={e => { setLimit(Number(e.target.value)); page('') }}>
    {[20, 50, 100].map(n => <option key={n}>{n}</option>)}
  </select>} />}>
    <ReadState query={entries} />
    {entries.data && <>
      <ListDetail title={t('history') + ' #' + id} onClose={() => setId('')} list={<>
        <Records caption={t('history')} rows={entries.data.items} getRowId={r => r.id} columns={[
          { header: t('time'), cell: ({ row }) => <Clock value={row.original.created_at} /> },
          { header: t('actor'), accessorFn: r => r.actor ?? t('system') },
          { header: t('action'), cell: ({ row }) => <button type="button" aria-expanded={row.id === id}
            className="min-h-row text-left underline" onClick={() => setId(row.id)}>{row.original.action}</button> },
          { header: t('subject'), accessorKey: 'subject' },
        ]} />
        <div className="flex flex-wrap justify-end gap-2">
          {before && <Button label={t('newest')} intent="secondary" onClick={() => page('')} />}
          {entries.data.next_cursor && <Button label={t('more')} intent="secondary" onClick={() => page(entries.data?.next_cursor ?? '')} />}
        </div>
      </>}>
        {id && <div className="grid gap-3">
          <ReadState query={detail} />
          {event && <Details items={[
            ['ID', event.id], [t('time'), <Clock value={event.created_at} />], [t('actor'), event.actor ?? t('system')],
            [t('action'), event.action], [t('subject'), event.subject],
          ]} />}
        </div>}
      </ListDetail>
    </>}
  </Section>
}
