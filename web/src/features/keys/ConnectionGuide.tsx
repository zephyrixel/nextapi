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
  return <>
    <Field label={t('endpoint')} control={<select className="control" value={path} onChange={e => setPath(e.target.value)}>
      <option value="/v1">OpenAI</option>
      <option value="/backend-api/codex">Codex</option>
    </select>} />
    <code className="select-all break-all">{endpoint}</code>
    <select className="control" aria-label="OS" value={platform} onChange={e => setPlatform(e.target.value)}>
      <option value="unix">Linux / macOS</option><option value="windows">Windows PowerShell</option>
    </select>
    <code className="select-all break-all">{command}</code>
    <a download={filename} href={'data:text/plain;charset=utf-8,' + encodeURIComponent(command + '\n')}
      className="text-action underline">{filename} ↓</a>
  </>
}
