import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Command, LoadMore, ReadState, Records, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'

export function Members({ id }: { id: string }) {
  const { t } = useTranslation('routing')
  const [before, setBefore] = useState('')
  const [selected, setSelected] = useState<ReadonlyMap<string, string>>(new Map())
  const members = useResource('searchUsers', { query: { group_id: id, ...before && { before } } })
  const ids = [...selected.keys()]
  return <>
    <ReadState query={members} />
    {members.data && <>
      <Records caption={t('memberList')} rows={members.data.items} getRowId={u => u.id}
        selection={{ kind: 'explicit', revisions: selected }} getRowLabel={u => u.display_name} revision={u => u.revision}
        onSelect={items => { if (items.size <= 100) setSelected(items) }} columns={[
          { header: t('member'), accessorKey: 'display_name' }, { header: 'ID', accessorKey: 'id' },
          { header: 'RPM', accessorKey: 'rpm' },
        ]} />
      <LoadMore cursor={members.data.next_cursor} next={setBefore} back={before ? () => setBefore('') : undefined} />
      {ids.length > 0 && <Command key={ids.join()} op="setMemberFactors" label={t('apply')} action="price_factor"
        confirm={data => t('reviewFactors', { ids: ids.join(', '), factor: data.get('factor') || 1 })}
        params={(data, header) => ({ header, path: { id }, body: { user_ids: ids, factor: String(data.get('factor')) || null } })}
        onDone={() => setSelected(new Map())}>
        <p>{t('users')} · {ids.join(', ')}</p>
        <Field label={t('factor')} hint={t('clear')} control={<Input name="factor" inputMode="decimal" pattern="[0-9]+([.][0-9]+)?" />} />
      </Command>}
    </>}
  </>
}
