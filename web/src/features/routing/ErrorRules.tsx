import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Input } from '@/shared/ui/primitives/input'

const causes = ['no_candidate','model_permission','authorization','upstream_limit','deadline','unavailable','connect','open']

const statuses = [422, 429, 502, 503, 504]
export const allowsRetry = (status: number | undefined) => status === 429 || status === 503

export function ErrorRules({ rules }: { rules: Schema['ErrorRule'][] }) {
  const { t } = useTranslation('routing')
  const [codes, setCodes] = useState(() => Object.fromEntries(rules.map(r => [r.cause, r.public_status])))
  return <details className="min-w-0">
    <summary className="min-h-touch cursor-pointer font-medium">{t('rules')} · {rules.length}</summary>
    <p className="my-3 text-sm text-muted-foreground">{t('retry')}</p>
    {causes.map(cause => {
      const rule = rules.find(r => r.cause === cause)
      const code = codes[cause]
      return <div key={cause} className="grid items-center gap-2 border-t py-2 sm:grid-cols-3">
        <input type="hidden" name="cause" value={cause} />
        <label htmlFor={cause}>{t(cause)}</label>
        <select id={cause} name={'status-' + cause} value={code || ''} className="control"
          onChange={e => setCodes({ ...codes, [cause]: Number(e.target.value) })}>
          <option value="">{t('default')}</option>
          {statuses.map(value => <option key={value}>{value}</option>)}
        </select>
        {(allowsRetry(code)) && <Input type="number" name={'retry-' + cause} defaultValue={rule?.retry_seconds ?? ''}
          min="1" max="3600" aria-label={t(cause) + ' Retry-After'} placeholder="Retry-After" />}
      </div>
    })}
  </details>
}
