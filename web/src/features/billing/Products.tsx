import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { ListDetail, Command, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export default function Products() {
  const { t } = useTranslation('billing')
  const products = useResource('listProducts', {})
  const [selected, setSelected] = useState('')
  const current = products.data?.find(p => JSON.stringify([p.product_id, p.method]) === selected)
  return <>
    <ReadState query={products} />
    <ListDetail title={current?.title ?? t('product')} onClose={() => setSelected('')} list={<>
      {products.data && <Records caption={t('products')} rows={products.data} getRowId={r => JSON.stringify([r.product_id, r.method])} columns={[
        { header: t('product'), cell: ({ row }) => <button type="button" className="min-h-row underline" onClick={() => setSelected(row.id)}>{row.original.title}</button> },
        { header: t('method'), accessorKey: 'method' }, { header: t('bonus'), accessorKey: 'bonus_minor' },
        { header: t('status'), accessorFn: p => t(p.enabled ? 'enabled' : 'disabled') },
      ]} />}
    </>}>
      {current && <Section title={current.product_id + ' · ' + current.method} key={selected + current.revision}>
        <Command op="publishProduct" label={t('publish')} action="publish_product" invalidate={['listProducts']}
          confirm={data => t('publish') + ' · ' + data.get('title') + ' · ' + current.method}
          params={(data, header) => ({ header, body: { ...current, title: String(data.get('title')),
            bonus_minor: String(data.get('bonus_minor')), enabled: data.has('enabled') } })}>
          <Field label={t('product')} control={<Input name="title" maxLength={96} defaultValue={current.title} required />} />
          <Field label={t('bonus')} control={<Input name="bonus_minor" inputMode="numeric" pattern="[0-9]+" defaultValue={current.bonus_minor} required />} />
          <label className="flex min-h-touch items-center gap-2"><input name="enabled" type="checkbox" defaultChecked={current.enabled} />{t('enabled')}</label>
        </Command>
      </Section>}
    </ListDetail>
  </>
}
