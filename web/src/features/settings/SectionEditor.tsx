import { useState } from 'react'
import { queryClient } from '@/api/query-client'
import { useTranslation } from 'react-i18next'
import { Command, Details, ReadState, Section, useResource } from '@/features/ops/admin'
import { Button } from '@/shared/ui/Button'
import { Switch } from '@/shared/ui/Switch'
import { useDraft } from './DraftGuard'
import { fields, settingValue, type SettingSection } from './types'
import { SiteTitle } from './SiteTitle'

export function SectionEditor({ section, writable }: { section: SettingSection; writable: boolean }) {
  const { t } = useTranslation('settings')
  const query = useResource('getSettings', { path: { section } })
  const current = query.data && settingValue(query.data, section)
  return <Section title={t(section === 'site' ? 'siteTitle' : fields[section])}>
    <ReadState query={query} />
    {query.data && (current === undefined ? <p role="alert">{t('unsupported')}</p>
      : <Editor section={section} current={current} etag={query.etag} writable={writable} />)}
  </Section>
}

function Editor({ section, current, etag, writable }: {
  section: SettingSection; current: string | boolean; etag: string | undefined; writable: boolean
}) {
  const { t } = useTranslation('settings')
  const { setDirty } = useDraft()
  const [edit, setEdit] = useState<{ base: string | boolean; etag: string | undefined; draft: string | boolean | null }>()
  const draft = edit ? edit.draft : current
  const conflicted = edit && edit.etag !== etag
  const display = (value: string | boolean | null) => value === null ? t('restoreDefault') : typeof value === 'string' ? value : t(value ? 'on' : 'off')
  const change = (value: typeof draft) => {
    setDirty(value !== current)
    setEdit(value === current ? undefined : { base: edit?.base ?? current, etag: edit?.etag ?? etag, draft: value })
  }
  if (!writable) return <p>{display(current)}</p>
  return <>
    {!etag && <p role="alert">{t('missing')}</p>}
    {conflicted && <>
      <p role="alert" className="text-warning">{t('conflict')}</p>
      <Details items={[[t('previous'), display(edit.base)], [t('current'), display(current)], [t('draft'), display(draft)]]} />
    </>}
    <Command key={etag} op="updateSettings" action="settings" label={t('saveSection')} disabled={!etag || !edit}
      confirm={conflicted ? t('replace') : t('confirm', { value: display(draft) })} invalidate={['getSettings']}
      params={(_, header) => {
        if (!etag || (typeof draft === 'string' && !draft.trim())) return null
        return { header: { ...header, 'If-Match': etag }, path: { section }, body: { fields: [{
          name: fields[section], change: draft === null ? { mode: 'clear' as const } : { mode: 'set' as const, value: draft },
        }] } }
      }} onDone={() => {
        setEdit(undefined)
        setDirty(false)
        if (section === 'site') void queryClient.invalidateQueries({ queryKey: ['public', 'publicSite'] })
      }}>
      {typeof draft === 'boolean' ? <Switch label={t(fields[section])} checked={draft} onCheckedChange={change} />
        : <SiteTitle value={draft} change={change} />}
      {edit && <Button className="justify-self-start" label={t('revert')} intent="secondary" onClick={() => change(current)} />}
    </Command>
  </>
}
