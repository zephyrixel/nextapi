import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'
import { chat } from '@/api/chat'
import { profiles } from '@/api/generated/profiles'
import { useRead } from '@/api/useRead'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { RequestStatus } from '@/shared/ui/RequestStatus'
import { Switch } from '@/shared/ui/Switch'

type Phase = 'idle' | 'sending' | 'received' | 'stopped' | 'interrupted'

export function ChatWorkspace() {
  const { t } = useTranslation('usage')
  const { state } = useLocation()
  const workspace = useRead('getWorkspace', {})
  const groups = workspace.isSuccess ? workspace.data.groups : []
  const [selected, setSelected] = useState<string>(state?.group ?? '')
  const group = groups.find(g => g.id === selected) ?? groups[0]
  const catalog = useRead('capabilities', { query: { operation: 'chat', group_id: group?.id ?? '' } }, !!group)
  const entries = catalog.isSuccess ? catalog.data.entries.filter(entry => entry.operation === 'chat'
    && entry.billable && profiles.chat.some(profile => profile.required.every(field => entry.required_fields.includes(field)))) : []
  const models = [...new Set(entries.flatMap(entry => entry.models))]
  const [model, setModel] = useState<string>(state?.model ?? '')
  const current = models.includes(model) ? model : models[0]
  const available = entries.filter(entry => current && entry.models.includes(current))
  const streaming = profiles.chat.some(p => p.transports.includes('sse') && p.optional.includes('stream'))
    && available.some(entry => entry.transports.includes('sse') && entry.optional_fields.includes('stream'))
  const nonStreaming = profiles.chat.some(p => p.transports.includes('json')) && available.some(entry => entry.transports.includes('json'))
  const [stream, setStream] = useState(true)
  const useStream = streaming && (stream || !nonStreaming)
  const [reply, setReply] = useState('')
  const [phase, setPhase] = useState<Phase>('idle')
  const [call, setCall] = useState('')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  const busy = phase === 'sending'
  const ready = !!group && !!current && (nonStreaming || streaming) && !catalog.isFetching
  return <>
    <header>
      <h1 className="page-title">{t('chat')}</h1>
      <p className="text-sm text-muted-foreground">{t('paid')}</p>
    </header>
    <div className="grid items-start gap-4 lg:grid-cols-2">
      <form className="panel grid min-w-0 gap-4" autoComplete="off" onSubmit={async event => {
        event.preventDefault()
        if (request.current || !ready || !current) return
        const field = event.currentTarget.elements.namedItem('credential')
        const message = event.currentTarget.elements.namedItem('message')
        if (!(field instanceof HTMLInputElement) || !(message instanceof HTMLTextAreaElement)) return
        if (!message.value.trim() || !field.value.trim()) return
        const key = field.value.trim()
        field.value = ''
        const controller = new AbortController()
        request.current = controller
        setPhase('sending')
        setReply('')
        setCall('')
        try {
          await chat({ model: current, message: message.value, stream: useStream }, key,
            controller.signal, setCall, text => setReply(old => old + text))
          setPhase(controller.signal.aborted ? 'stopped' : 'received')
        } catch {
          setPhase(controller.signal.aborted ? 'stopped' : 'interrupted')
        } finally {
          request.current = null
        }
      }}>
        <RequestStatus state={workspace} />
        {group && <RequestStatus state={catalog} />}
        {(workspace.isError || catalog.isError) && <Button label={t('retry')} intent="secondary"
          onClick={() => void (workspace.isError ? workspace : catalog).refetch()} />}
        <fieldset disabled={busy} className="grid min-w-0 gap-3">
          <Field label={t('group')} control={<select className="control" value={group?.id ?? ''}
            onChange={e => setSelected(e.target.value)} required>
            {groups.map(g => <option key={g.id} value={g.id}>{g.name} · {g.platform}</option>)}
          </select>} />
          <Field label={t('model')} control={<select className="control" required value={current ?? ''}
            onChange={e => setModel(e.target.value)}>
            {models.map(value => <option key={value}>{value}</option>)}
          </select>} />
          {((workspace.isSuccess && !group) || (catalog.isSuccess && !streaming && !nonStreaming)) &&
            <p role="status">{t('noModel')}</p>}
          <Switch label={t('stream')} disabled={busy || !streaming || !nonStreaming} checked={useStream} onCheckedChange={setStream} />
          <Field label={t('credential')} hint={t('matchGroup')} control={
            <Input name="credential" type="password" required autoComplete="off" pattern=".*\S.*" />
          } />
          <Field label={t('message')} control={<textarea className="control" name="message" required rows={5} maxLength={4096}
            onInput={e => e.currentTarget.setCustomValidity(e.currentTarget.value.trim() ? '' : t('required'))} />} />
        </fieldset>
        {busy ? <Button label={t('stop')} intent="danger" onClick={() => request.current?.abort()} />
          : <Button type="submit" label={t('send')} intent="primary" disabled={!ready} />}
      </form>
      <section className="panel grid min-w-0 gap-4">
        <h2 className="text-lg font-semibold">{t('reply')}</h2>
        <p role="status" className="text-sm text-muted-foreground">{t(phase)}</p>
        {reply && <div className="max-h-[60vh] overflow-auto whitespace-pre-wrap" tabIndex={0}
          role="region" aria-label={t('reply')} aria-live="off">{reply}</div>}
        {call && <Link to={'/calls/' + encodeURIComponent(call)}>{t('details')} · #{call}</Link>}
        {(phase === 'stopped' || phase === 'interrupted') && <Link to="/usage">{t('usage')}</Link>}
      </section>
    </div>
  </>
}
