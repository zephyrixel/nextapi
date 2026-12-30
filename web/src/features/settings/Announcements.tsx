import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { ListDetail, Clock, Command, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { useDraft } from './DraftGuard'

export default function Announcements() {
  const { t } = useTranslation('settings')
  const { leave, setDirty } = useDraft()
  const [selected, setSelected] = useState<Schema['Bulletin'] | null>()
  const list = useResource('publishedAnnouncements', {})
  const close = () => { setSelected(undefined); setDirty(false) }
  return <>
    <ListDetail title={t('announcements')} onClose={() => leave(close)} list={
      <Section title={t('announcements')} action={<Button label={t('newPost')} intent="primary" onClick={() => leave(() => setSelected(null))} />}>
        <ReadState query={list} />
        {list.data && <Records caption={t('published')} rows={list.data.items} getRowId={p => p.id} pageSize={15} columns={[
          { header: t('subject'), cell: ({ row }) => <button type="button" className="min-h-touch text-left underline" onClick={() => leave(() => setSelected(row.original))}>{row.original.title}</button> },
          { header: t('group'), accessorFn: p => p.group_id ?? t('everyone') },
          { header: t('expires'), cell: ({ row }) => <Clock value={row.original.expires_at} /> },
          { header: t('readers'), accessorFn: p => p.readers ?? '—' },
        ]} />}
      </Section>
    }>
      {selected !== undefined && list.data && <Section key={selected?.id ?? 'new'} title={selected ? t('editPost') : t('newPost')}>
        {selected ? <>
          <Command op="editAnnouncement" action="publish_announcement" label={t('saveSection')} invalidate={['publishedAnnouncements']}
            onEdit={() => setDirty(true)} onDone={close} confirm={t('editPost') + ' · ' + selected.title}
            params={(data, header) => ({ path: { id: selected.id }, header: { ...header, 'If-Match': `"${selected.revision}"` }, body: body(data) })}>
            <Post current={selected} />
          </Command>
          <Command op="withdrawAnnouncement" action="withdraw_announcement" label={t('withdraw')} danger confirm={t('withdraw') + ' · ' + selected.title}
            invalidate={['publishedAnnouncements']} onDone={close}
            params={(_, header) => ({ path: { id: selected.id }, header: { ...header, 'If-Match': `"${selected.revision}"` } })} />
        </> : <Command op="publishAnnouncement" label={t('publish')} action="publish_announcement" invalidate={['publishedAnnouncements']}
          onDone={close} onEdit={() => setDirty(true)} confirm={data => t('publish') + ' · ' + data.get('title') + ' · ' + (data.get('group_id') || t('everyone'))}
          params={(data, header) => ({ header, body: body(data) })}><Post /></Command>}
      </Section>}
    </ListDetail>
  </>
}

function body(data: FormData): Schema['Publish'] {
  return { title: String(data.get('title')).trim(), body: String(data.get('body')),
    expires_at: new Date(String(data.get('expires_at'))).toISOString(), group_id: String(data.get('group_id')) || null }
}

function Post({ current }: { current?: Schema['Bulletin'] }) {
  const { t } = useTranslation('settings')
  const expiry = current && new Date(current.expires_at)
  const local = expiry && new Date(expiry.getTime() - expiry.getTimezoneOffset() * 60000).toISOString().slice(0,16)
  return <>
    <Field label={t('subject')} control={<Input name="title" defaultValue={current?.title} required />} />
    <Field label={t('body')} control={<textarea name="body" maxLength={8192} rows={5} className="control" defaultValue={current?.body} required />} />
    <div className="grid gap-3 md:grid-cols-2">
      <Field label={t('group')} hint={t('scopeHint')} control={<Input name="group_id" defaultValue={current?.group_id ?? ''} pattern="[1-9][0-9]*" inputMode="numeric" />} />
      <Field label={t('expires')} control={<Input name="expires_at" type="datetime-local" defaultValue={local} required />} />
    </div>
  </>
}
