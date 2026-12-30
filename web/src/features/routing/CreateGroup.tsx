import { useTranslation } from 'react-i18next'
import { Command, ReadState, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export default function CreateGroup({ created }: { created: (id: string) => void }) {
  const { t } = useTranslation('routing')
  const options = useResource('integrationOptions', {})
  const platforms = new Set(options.data?.providers.flatMap(p => p.platform ? [p.platform] : []))
  if (options.data && !options.data.enabled) platforms.add('simulated')
  return <>
    <ReadState query={options} />
    {!platforms.size && options.data && <p>{t('noProvider')}</p>}
    {platforms.size > 0 && <Command op="createGroup" action="create_group" label={t('create')} invalidate={['listGroups']}
      params={(data, header) => {
        const list = (key: string) => [...new Set(String(data.get(key)).trim().split(/[\s,]+/).filter(Boolean))]
        const member_ids = list('member_ids')
        const models = list('models')
        if (!member_ids.length || !models.length || member_ids.some(id => !/^[1-9]\d*$/.test(id))) return null
        return { header, body: { name: String(data.get('name')).trim(), platform: String(data.get('platform')),
          mixed: data.has('mixed'), models, member_ids } }
      }} onDone={({ id }) => created(id)}>
      <Field label={t('name')} control={<Input name="name" required />} />
      <Field label={t('platform')} control={<select className="control" name="platform" required>
        {[...platforms].map(platform => <option key={platform}>{platform}</option>)}
      </select>} />
      <Field label={t('models')} control={<Input name="models" required />} />
      <Field label={t('members')} control={<Input name="member_ids" required />} />
      <label className="flex min-h-touch items-center gap-2"><input type="checkbox" name="mixed" />{t('mixed')}</label>
    </Command>}
  </>
}
