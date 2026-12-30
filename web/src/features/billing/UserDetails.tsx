import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Choices, Command, scalarParams, Details, ReadState, Section, useMember, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { Permissions } from './Permissions'

export default function UserDetails({ user }: { user: Schema['UserRow'] }) {
  const { t } = useTranslation(['billing', 'ops'])
  const { member } = useMember()
  const [tab, setTab] = useState('groups')
  const path = { id: user.id }
  const identities = useResource('memberIdentities', { path }, tab === 'identities')
  const profiles = useResource('profiles', { query: { users: user.id } }, tab === 'profile')
  const version = { 'If-Match': `"${user.revision}"` }
  const self = member?.id === user.id
  return <Section title={user.display_name + ' · #' + user.id}>
    <Choices label={t('users')} value={tab} onChange={setTab} options={[
      ['groups', t('groups')], ['identities', t('identities')], ['profile', t('profile')],
      ...!self && user.enabled ? [['permissions', t('permissions')] as const] : [],
      ...!self ? [['status', t('status')] as const] : [],
    ]} />
    {tab === 'groups' && <>
      <p>{t('capacity', { count: user.capacity, rpm: user.rpm })}</p>
      {!user.groups.length && <p>{t('app:empty')}</p>}
      {user.groups.map(group => <div key={group} className="grid items-end gap-2 border-t pt-3 sm:grid-cols-[1fr_auto]">
        <Command op="setGroupRpm" label={t('set')} action="group_rpm"
          params={(data, header) => ({ path: { ...path, group }, header, body: { kind: 'set' as const, rpm: Number(data.get('rpm')) } })}>
          <Field label={t('rpm', { group })} control={<Input type="number" required min={0} max={1000000} name="rpm" />} />
        </Command>
        <Command op="setGroupRpm" label={t('default')} action="group_rpm" confirm={t('rpm', { group }) + ' · ' + t('default')}
          params={(_, header) => ({ path: { ...path, group }, header, body: { kind: 'clear' as const } })} />
      </div>)}
    </>}
    {tab === 'identities' && <><ReadState query={identities} /><p>{identities.data?.join(', ') || (identities.data && t('app:empty'))}</p></>}
    {tab === 'profile' && <>
      <ReadState query={profiles} />
      {profiles.data && <Details items={profiles.data.fields.map(field => [field.name,
        profiles.data?.values.find(v => v.user_id === user.id && v.field_id === field.id)?.value])} />}
      <p>{t('ops:blocked')}</p>
    </>}
    {tab === 'permissions' && !self && user.enabled && <Permissions user={user} />}
    {tab === 'status' && !self && <>
      <Command op="renameMember" action="rename_member" label={t('rename')} invalidate={['searchUsers']}
        params={(form, header) => scalarParams('renameMember', { header: { ...header, ...version }, path, body: String(form.get('name')).trim() })}>
        <Field label={t('name')} control={<Input name="name" defaultValue={user.display_name} required />} />
      </Command>
      <Command op="setUserStatus" label={t(user.enabled ? 'disabled' : 'enabled')} danger={user.enabled} action="user_status"
        confirm={user.display_name + ' · ' + t(user.enabled ? 'warning' : 'enabled')} invalidate={['searchUsers']}
        params={(_, header) => ({ header: { ...header, ...version }, path, body: { enabled: !user.enabled } })} />
      <Command op="deleteMember" action="delete_member" danger label={t('deleteUser')} confirm={t('removeUser', { name: user.display_name, id: user.id })}
        invalidate={['searchUsers']} params={(_, header) => ({ header: { ...header, ...version }, path })} />
    </>}
  </Section>
}
