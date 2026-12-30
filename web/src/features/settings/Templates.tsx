import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '@/api/http'
import { Command, ReadState, Section, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Button } from '@/shared/ui/Button'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { useDraft } from './DraftGuard'

export default function Templates() {
  const { t, i18n } = useTranslation('settings')
  const { leave } = useDraft()
  const [event, setEvent] = useState('register')
  const [locale, setLocale] = useState(i18n.language === 'en' ? 'en' : 'zh')
  const query = useResource('mailTemplate', { path: { event, locale } })
  return <Section title={t('templates')}>
    <div className="grid gap-3 sm:grid-cols-2">
      <Field label={t('event')} control={<select className="control" value={event}
        onChange={e => { const value = e.target.value; leave(() => setEvent(value)) }}>
        {['register','login','reset'].map(k => <option key={k} value={k}>{t(k)}</option>)}
      </select>} />
      <Field label={t('language')} control={<select className="control" value={locale}
        onChange={e => { const value = e.target.value; leave(() => setLocale(value)) }}>
        <option value="zh">中文</option><option value="en">English</option>
      </select>} />
    </div>
    <ReadState query={query} />
    {query.data && <Editor key={event + locale} data={query.data} />}
    <h3 className="border-t pt-4 font-semibold">{t('submission')}</h3>
    <Command op="testSubmission" repeatable successLabel={t('testOk')} label={t('sendTest')} confirm={t('testHint')} params={data => ({ body: { deliver: data.has('deliver') } })}>
      <label className="flex min-h-touch items-center gap-2"><input type="checkbox" name="deliver" />{t('deliver')}</label>
    </Command>
  </Section>
}

function Editor({ data }: { data: Schema['TemplateView'] }) {
  const { t } = useTranslation('settings')
  const { setDirty } = useDraft()
  const [edit, setEdit] = useState<Schema['MailTemplate']>()
  const draft = edit ?? data.template
  const preview = useMutation({ gcTime: 0, mutationFn: (body: Schema['MailTemplate']) => api('previewTemplate', { body }) })
  const current = preview.variables === draft && preview.isSuccess
  const changed = draft.revision !== data.template.revision
  const path = { event: draft.event, locale: draft.locale }
  function change(next?: Schema['MailTemplate']) {
    setEdit(next)
    setDirty(!!next)
    preview.reset()
  }
  return <div className="grid min-w-0 items-start gap-4 lg:grid-cols-2">
    <div className="grid min-w-0 gap-3">
      <form className="grid gap-3" onSubmit={e => { e.preventDefault(); preview.mutate(draft) }}>
        <Field label={t('subject')} control={<Input maxLength={160} required value={draft.title}
          onChange={e => change({ ...draft, title: e.target.value })} />} />
        <Field label={t('body')} hint={t('variables')} control={<textarea className="control" maxLength={4096} required rows={6}
          value={draft.body} onChange={e => change({ ...draft, body: e.target.value })} />} />
        <div className="flex flex-wrap gap-2">
          <Button intent="secondary" label={t('resetDraft')} onClick={() => change({ ...data.defaults, revision: data.template.revision })} />
          <Button intent="secondary" type="submit" label={t('preview')} busy={preview.isPending} />
        </div>
      </form>
      <RequestStatus state={preview} />
      {changed && <p role="alert">{t('conflict')}</p>}
      {current && <Command op="saveTemplate" action="save_template" label={t('save')} invalidate={['mailTemplate']}
        params={(_, header) => ({ header, body: { ...draft, revision: data.template.revision } })}
        confirm={changed ? t('replace') : t('save')} onDone={() => change()} />}
      {data.template.revision !== '0' && <Command op="restoreTemplate" action="restore_template" danger label={t('restoreDefault')}
        invalidate={['mailTemplate']} confirm={t('restoreDefault') + ' · ' + draft.event + ' / ' + draft.locale}
        params={(_, header) => ({ header, path, body: { revision: data.template.revision } })} onDone={() => change()} />}
    </div>
    <article className="grid gap-3 rounded-panel bg-muted p-4 wrap-anywhere" aria-live="polite">
      <h3 className="font-semibold">{current ? t('preview') : t('current')} · {current ? draft.title : data.template.title}</h3>
      <p className="whitespace-pre-wrap">{current ? preview.data?.preview : data.preview}</p>
    </article>
  </div>
}
