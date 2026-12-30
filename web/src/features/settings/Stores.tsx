import { useTranslation } from 'react-i18next'
import { Command, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { useDraft } from './DraftGuard'

export default function Stores() {
  const { t } = useTranslation('settings')
  const { setDirty } = useDraft()
  const stores = useResource('listImageStores', {})
  return <Section title={t('stores')}>
    <p className="text-sm text-muted-foreground">{t('storageNote')}</p>
    <ReadState query={stores} />
    {stores.data && <>
      <Records caption={t('stores')} rows={stores.data} getRowId={s => s.id} columns={[
        { header: t('storeName'), accessorKey: 'name' }, { header: t('hours'), accessorKey: 'retention_hours' },
        { header: t('objects'), accessorKey: 'objects' },
        { header: t('action'), cell: ({ row: { original: store } }) => store.active ? t('active') :
          <div className="flex flex-wrap gap-2">
            <Command op="setImageStore" action="image_store" label={t('activate')} invalidate={['listImageStores']}
              confirm={t('activate') + ' · ' + store.name} params={(_, header) => ({ header, body: { action: 'activate' as const, id: store.id } })} />
            {store.objects === 0 && <Command op="setImageStore" action="retire_store" danger label={t('deleteStore')} invalidate={['listImageStores']}
              confirm={t('deleteStore') + ' · ' + store.name} params={(_, header) => ({ header, body: { action: 'delete' as const, id: store.id } })} />}
          </div> },
      ]} />
      <Command op="checkImageStore" repeatable successLabel={t('ok')} label={t('check')} params={() => ({})} />
      <Command op="setImageStore" action="image_store" label={t('create')} invalidate={['listImageStores']}
        confirm={data => t('create') + ' · ' + data.get('name')} onEdit={() => setDirty(true)} onDone={() => setDirty(false)}
        params={(data, header) => ({ header, body: { action: 'create' as const, name: String(data.get('name')), retention_hours: Number(data.get('retention_hours')) } })}>
        <div className="grid gap-3 md:grid-cols-2">
          <Field label={t('name')} control={<Input required name="name" maxLength={128} />} />
          <Field label={t('hours')} control={<Input required type="number" name="retention_hours" min={1} max={720} defaultValue={24} />} />
        </div>
      </Command>
    </>}
  </Section>
}
