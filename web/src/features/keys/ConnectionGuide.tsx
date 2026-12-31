import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Field } from '../../shared/ui/Field'

export function ConnectionGuide() {
  const { t } = useTranslation('keys')
  const [platform, setPlatform] = useState('unix')
  const [path, setPath] = useState('/v1')
  const endpoint = new URL(path, location.origin).href
  const command = platform === 'windows' ? `$env:OPENAI_BASE_URL = "${endpoint}"` : `export OPENAI_BASE_URL="${endpoint}"`
  const filename = platform === 'windows' ? 'endpoint.ps1' : 'endpoint.sh'
  const table = ['client,base_url', 'OpenAI,' + location.origin + '/v1', 'Codex,' + location.origin + '/backend-api/codex'].join('\r\n')
  return <section className="panel grid min-w-0 gap-3">
    <h2 className="text-lg font-semibold">{t('guide')}</h2>
    <p className="text-sm text-muted-foreground">{t('configure')}</p>
    <ol className="list-decimal space-y-1 pl-5 text-sm">
      <li>{t('stepEndpoint')}</li><li>{t('stepEnv')}</li><li>{t('stepCheck')}</li>
    </ol>
    <Field label={t('endpoint')} control={<select className="control" value={path} onChange={e => setPath(e.target.value)}>
      <option value="/v1">OpenAI</option>
      <option value="/backend-api/codex">Codex</option>
    </select>} />
    <code className="select-all break-all">{endpoint}</code>
    <select className="control" aria-label={t('os')} value={platform} onChange={e => setPlatform(e.target.value)}>
      <option value="unix">Linux / macOS</option><option value="windows">Windows PowerShell</option>
    </select>
    <code className="select-all break-all">{command}</code>
    <a download={filename} href={'data:text/plain;charset=utf-8,' + encodeURIComponent(command + '\n')}
      className="w-fit">{filename} ↓</a>
    <a className="w-fit" href={'data:text/csv;charset=utf-8,' + encodeURIComponent(table)}
      download="endpoints.csv">{t('downloadEndpoints')} ↓</a>
  </section>
}
