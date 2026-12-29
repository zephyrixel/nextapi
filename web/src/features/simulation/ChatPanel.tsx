import { useEffect, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { chat } from '../../api/chat'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { Switch } from '../../shared/ui/Switch'

export function ChatPanel({ models, material, refresh }: {
  models: string[]
  material: string | undefined
  refresh: (id: string) => Promise<void>
}) {
  const { t } = useTranslation('simulation')
  const [stream, setStream] = useState(true)
  const [busy, setBusy] = useState(false)
  const [reply, setReply] = useState('')
  const [failed, setFailed] = useState(false)
  const request = useRef<AbortController | null>(null)
  useEffect(() => () => request.current?.abort(), [])
  return (
    <form className="panel grid gap-4" onSubmit={async event => {
      event.preventDefault()
      if (!material || request.current) return
      const fields = new FormData(event.currentTarget)
      const input = { model: String(fields.get('model')), message: String(fields.get('message')), stream }
      const controller = new AbortController()
      request.current = controller
      let call = ''
      setBusy(true)
      setFailed(false)
      setReply('')
      try {
        await chat(input, material, controller.signal, id => { call = id }, text => setReply(old => old + text))
      } catch {
        setFailed(true)
      } finally {
        request.current = null
        setBusy(false)
        await refresh(call)
      }
    }}>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-lg font-semibold">Chat · {stream ? 'SSE' : 'JSON'}</h2>
        <Switch label={t('stream')} disabled={busy} checked={stream} onCheckedChange={setStream} />
      </div>
      <Field label={t('model')} control={
        <select className="control" name="model" disabled={busy} required>
          {models.map(model => <option key={model}>{model}</option>)}
        </select>
      } />
      <Field label={t('message')} hint={material ? t('estimate') : t('choose')} control={
        <textarea rows={3} maxLength={4096} required name="message" className="control" autoComplete="off" />
      } />
      {busy
        ? <Button label={t('stop')} intent="danger" onClick={() => request.current?.abort()} />
        : <Button type="submit" label={t('send')} intent="primary" disabled={!material || !models.length} />}
      <output className="whitespace-pre-wrap wrap-anywhere" aria-label={t('reply')}>{reply}</output>
      {failed && <p role="alert">{t('interrupted')}</p>}
    </form>
  )
}
