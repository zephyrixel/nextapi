import { useTranslation } from 'react-i18next'
import type { Schema } from '../../api/http'

const causes = ['no_candidate','model_permission','authorization','upstream_limit','deadline','unavailable','connect','open']

export function ErrorRules({ rules }: { rules: Schema['ErrorRule'][] }) {
  const { t } = useTranslation('routing')
  return <details className="min-w-0">
    <summary className="cursor-pointer text-action">{t('rules')} · {rules.length}</summary>
    <p className="my-3 text-sm text-secondary">{t('retry')}</p>
    {causes.map(cause => {
      const rule = rules.find(r => r.cause === cause)
      return <div key={cause} className="grid grid-cols-2 items-center gap-2 border-t border-subtle py-2 sm:grid-cols-3">
        <input type="hidden" name="cause" value={cause} />
        <label className="col-span-2 sm:col-span-1" htmlFor={cause}>{t(cause)}</label>
        <select id={cause} name={'status-' + cause} defaultValue={rule?.public_status ?? ''} className="control">
          <option value="">{t('default')}</option>
          {[422,429,502,503,504].map(code => <option key={code}>{code}</option>)}
        </select>
        <input className="control" type="number" name={'retry-' + cause} defaultValue={rule?.retry_seconds ?? ''}
          min="1" max="3600" aria-label={t(cause) + ' Retry-After'} placeholder="Retry-After" />
      </div>
    })}
  </details>
}
