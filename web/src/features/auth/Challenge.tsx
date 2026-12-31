import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '../../api/http'
import { Button } from '../../shared/ui/Button'

type Widget = NonNullable<Schema['IntegrationOptions']['captcha']>
type TencentResult = { ret: number; ticket: string; randstr: string }
type Instance = { destroy?(): void }

declare global {
  interface Window {
    TencentCaptcha?: new (appId: string, callback: (result: TencentResult) => void) => Instance & { show(): void }
    AliyunCaptchaConfig?: { region: string; prefix: string }
    initAliyunCaptcha?: (options: {
      SceneId: string
      mode: 'embed'
      element: string
      success: (proof: string) => void
      fail: () => void
      getInstance: (instance: Instance) => void
    }) => void
  }
}

const sources = {
  tencent: 'https://turing.captcha.qcloud.com/TCaptcha.js',
  aliyun: 'https://o.alicdn.com/captcha-frontend/aliyunCaptcha/AliyunCaptcha.js',
}

export function Challenge({ widget }: { widget: Widget }) {
  const { t } = useTranslation('auth')
  const id = 'captcha-' + useId().replace(/[^a-zA-Z0-9_-]/g, '')
  const open = useRef<() => void>(undefined)
  const [proof, setProof] = useState('')
  const [state, setState] = useState<'loading' | 'ready' | 'failed'>('loading')

  useEffect(() => {
    let active = true
    let instance: Instance | undefined
    const script = document.createElement('script')
    const success = (value: string) => { if (active) setProof(value) }
    const fail = () => { if (active) setState('failed') }
    const mount = () => {
      if (!active) return
      try {
        if (widget.provider === 'tencent' && window.TencentCaptcha) {
          const captcha = new window.TencentCaptcha(widget.app_id, ({ ret, ticket, randstr }) => {
            if (ret === 0 && ticket && randstr) success(JSON.stringify({ ticket, randstr }))
          })
          open.current = () => captcha.show()
          instance = captcha
        } else if (widget.provider === 'aliyun' && window.initAliyunCaptcha) {
          window.initAliyunCaptcha({
            SceneId: widget.scene_id, mode: 'embed', element: '#' + id, success,
            fail: () => success(''),
            getInstance: value => { if (active) instance = value; else value.destroy?.() },
          })
        } else return fail()
        setState('ready')
      } catch { fail() }
    }
    if (widget.provider === 'aliyun') {
      window.AliyunCaptchaConfig = { region: widget.region, prefix: widget.prefix }
    }
    if (widget.provider === 'tencent' ? window.TencentCaptcha : window.initAliyunCaptcha) mount()
    else {
      script.src = sources[widget.provider]
      script.onload = mount
      script.onerror = fail
      document.head.append(script)
    }
    return () => {
      active = false
      open.current = undefined
      script.remove()
      instance?.destroy?.()
    }
  }, [widget, id])

  if (state === 'failed') return <p role="alert">{t('challengeFailed')}</p>
  return <>
    <div id={id} className="min-w-0" />
    <input type="hidden" name="challenge" value={proof} />
    {proof ? <p role="status">{t('challengeDone')}</p> : widget.provider === 'tencent' &&
      <Button intent="secondary" label={t('challengeStart')} busy={state === 'loading'} onClick={() => open.current?.()} />}
  </>
}
