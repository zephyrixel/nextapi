import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { chat } from '../../api/chat'
import { useRead } from '../../api/useRead'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'
import { Switch } from '../../shared/ui/Switch'

export function ChatWorkspace() {
  const { t } = useTranslation('usage')
  const catalog = useRead('capabilities', { query: { operation: 'chat' } })
  const models = [...new Set(catalog.data?.entries.filter(m => m.billable).flatMap(m => m.models))]
  const [stream, setStream] = useState(true)
  const [reply, setReply] = useState('')
  const [failed, setFailed] = useState(false)
  const [busy, setBusy] = useState(false)
  const [call, setCall] = useState('')
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  return <form className="panel mx-auto grid max-w-2xl gap-4" onSubmit={async event => {
    event.preventDefault()
    if (request.current) return
    const fields = new FormData(event.currentTarget)
    const field = event.currentTarget.elements.namedItem('credential')
    if (!(field instanceof HTMLInputElement)) return
    const key = field.value.trim()
    field.value = ''
    const controller = new AbortController()
    request.current = controller
    setBusy(true)
    setFailed(false)
    setReply('')
    setCall('')
    try {
      await chat({ model: String(fields.get('model')), message: String(fields.get('message')), stream },
        key, controller.signal, setCall, text => setReply(old => old + text))
    } catch {
      setFailed(true)
    } finally {
      request.current = null
      setBusy(false)
    }
  }}>
    <h1 className="page-title">{t('chat')}</h1>
    <p>{t('paid')}</p>
    <RequestStatus state={catalog} />
    {catalog.isSuccess && !models.length && <p>{t('empty', { ns: 'app' })}</p>}
    <fieldset className="grid min-w-0 gap-3" disabled={busy || !models.length}>
      <Field label={t('credential')} control={<input className="control" name="credential" type="password" required autoComplete="off" />} />
      <Field label={t('model')} control={<select className="control" name="model" required>
        {models.map(model => <option key={model}>{model}</option>)}
      </select>} />
      <Field label={t('message')} control={<textarea className="control" name="message" required rows={4} maxLength={4096} />} />
      <Switch label={t('stream')} disabled={busy} checked={stream} onCheckedChange={setStream} />
    </fieldset>
    {busy ? <Button label={t('stop')} intent="danger" onClick={() => request.current?.abort()} />
      : <Button type="submit" label={t('send')} intent="primary" disabled={!models.length} />}
    <output className="whitespace-pre-wrap wrap-anywhere" aria-label={t('reply')}>{reply}</output>
    {failed && <p role="alert">{t('interrupted')}</p>}
    {call && <Link className="text-action underline" to={'/calls/' + call}>{t('history')} #{call}</Link>}
  </form>
}
