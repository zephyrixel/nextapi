import { useMutation } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { api, type Schema } from '../../api/http'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

function Editor({ data, reload }: { data: Schema['TemplateView']; reload: () => void }) {
  const { t } = useTranslation('settings')
  const [draft, setDraft] = useState(data.template)
  const preview = useMutation({ mutationFn: (body: Schema['MailTemplate']) => api('previewTemplate', { body }) })
  const save = useMutation({
    mutationFn: (body: Schema['MailTemplate']) => api('saveTemplate', {
      body, header: { 'Idempotency-Key': crypto.randomUUID() },
    }),
    onSuccess: reload,
  })
  const restore = useMutation({
    mutationFn: () => api('restoreTemplate', {
      path: { event: data.template.event, locale: data.template.locale },
      header: { 'Idempotency-Key': crypto.randomUUID() },
      body: { revision: data.template.revision },
    }),
    onSuccess: reload,
  })
  const current = preview.variables === draft && preview.isSuccess
  return <form className="grid min-w-0 gap-4" onSubmit={e => { e.preventDefault(); preview.mutate(draft) }}>
    <Field label={t('subject')} control={<input className="control" maxLength={160} required value={draft.title}
      onChange={e => setDraft({ ...draft, title: e.target.value })} />} />
    <Field label={t('body')} hint={t('variables')} control={<textarea className="control" maxLength={4096} required rows={6} value={draft.body}
      onChange={e => setDraft({ ...draft, body: e.target.value })} />} />
    <div className="flex flex-wrap gap-2">
      <Button intent="secondary" label={t('resetDraft')} onClick={() => setDraft({ ...data.defaults, revision: draft.revision })} />
      <Button intent="secondary" label={t('restoreDefault')} disabled={data.template.revision === '0'} busy={restore.isPending} onClick={() => restore.mutate()} />
      <Button intent="secondary" type="submit" label={t('preview')} busy={preview.isPending} />
      <Button intent="primary" disabled={!current} label={t('save')} busy={save.isPending} onClick={() => save.mutate(draft)} />
    </div>
    <RequestStatus state={preview} />
    <RequestStatus state={save} />
    <RequestStatus state={restore} />
    {(current || draft === data.template) && <article className="grid gap-3 rounded-panel bg-canvas p-4 [overflow-wrap:anywhere]">
      <h3 className="font-semibold">{draft.title}</h3>
      <p className="whitespace-pre-wrap">{current ? preview.data.preview : data.preview}</p>
    </article>}
  </form>
}

export function Templates() {
  const { t, i18n } = useTranslation('settings')
  const [event, setEvent] = useState('register')
  const [locale, setLocale] = useState(i18n.language === 'en' ? 'en' : 'zh')
  const template = useRead('mailTemplate', { path: { event, locale } })
  return <section className="panel grid min-w-0 gap-4">
    <h2 className="text-lg font-semibold">{t('templates')}</h2>
    <div className="grid grid-cols-2 gap-3">
      <Field label={t('event')} control={<select className="control min-w-0" value={event} onChange={e => setEvent(e.target.value)}>
        {['register','login','reset'].map(k => <option key={k} value={k}>{t(k)}</option>)}
      </select>} />
      <Field label={t('language')} control={<select className="control min-w-0" value={locale} onChange={e => setLocale(e.target.value)}>
        <option value="zh">中文</option><option value="en">English</option>
      </select>} />
    </div>
    <RequestStatus state={template} />
    {template.data && <Editor key={event + locale + template.data.template.revision} data={template.data} reload={template.refetch} />}
  </section>
}
