import { useTranslation } from 'react-i18next'
import { api } from '../../api/http'
import { useRead } from '../../api/useRead'
import { CommandForm } from '../../shared/ui/CommandForm'
import { Field } from '../../shared/ui/Field'
import { RequestStatus } from '../../shared/ui/RequestStatus'

export function CreateGroup({ created }: { created: (id: string) => void }) {
  const { t } = useTranslation('routing')
  const options = useRead('integrationOptions', {})
  const platforms = [...new Set(options.data?.providers.flatMap(p => p.platform ? [p.platform] : []))]
  return <details className="panel">
    <summary className="cursor-pointer font-semibold">{t('create')}</summary>
    <RequestStatus state={options} />
    {!platforms.length && options.data && <p>{t('noProvider')}</p>}
    {!!platforms.length && <CommandForm label={t('create')} submit={async (data, header) => {
      const row = await api('createGroup', { header, body: {
        name: String(data.get('name')), platform: String(data.get('platform')), mixed: false,
        models: String(data.get('models')).trim().split(/[\s,]+/),
        member_ids: String(data.get('members')).trim().split(/[\s,]+/),
      } })
      created(row.id)
    }}>
      <Field label={t('group')} control={<input className="control" name="name" required />} />
      <Field label={t('platform')} control={<select className="control" name="platform">
        {platforms.map(platform => <option key={platform}>{platform}</option>)}
      </select>} />
      <Field label={t('models')} control={<input className="control" name="models" required />} />
      <Field label={t('members')} control={<input className="control" name="members" required />} />
    </CommandForm>}
  </details>
}
