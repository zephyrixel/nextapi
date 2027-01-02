import { useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { FilterSheet } from '@/shared/ui/FilterSheet'

interface Props {
  scope: string
  name: string
  platform: string
  enabled: string
  platforms: string[]
  loadPlatforms: () => void
  compact: boolean
  filtering: boolean
  setFiltering: (open: boolean) => void
  apply: (name: string, params: URLSearchParams) => void
}

export function AccountFilters({ scope, name, platform, enabled, platforms, loadPlatforms, compact, filtering, setFiltering, apply }: Props) {
  const { t } = useTranslation('accounts')
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => {
    if (!compact && filtering) {
      input.current?.focus()
      setFiltering(false)
    }
  }, [compact, filtering, setFiltering])
  const filters = <form className="grid min-w-0 gap-3 md:grid-cols-[2fr_1fr_1fr_auto] md:items-end"
    key={scope} onSubmit={event => {
      event.preventDefault()
      const form = new FormData(event.currentTarget)
      const params = new URLSearchParams()
      for (const key of ['platform', 'enabled']) {
        const value = String(form.get(key))
        if (value) params.set(key, value)
      }
      apply(String(form.get('name')).trim(), params)
    }}>
    <Field label={t('search')} control={<Input ref={input} name="name" defaultValue={name} type="search" />} />
    <Field label={t('platform')} control={<select className="control" name="platform" onFocus={loadPlatforms} defaultValue={platform}>
      <option value="">{t('all')}</option>
      {platforms.map(p => <option key={p}>{p}</option>)}
    </select>} />
    <Field label={t('state')} control={<select className="control" name="enabled" defaultValue={enabled}>
      <option value="">{t('all')}</option><option value="true">{t('active')}</option><option value="false">{t('paused')}</option>
    </select>} />
    <Button type="submit" intent="secondary" label={t('filter')} />
  </form>
  return <>
    {compact ? <FilterSheet open={filtering} onOpenChange={setFiltering} title={t('filter')} description={t('local')}>
      {filters}
    </FilterSheet> : filters}
    {(platform || name || enabled) && <Button intent="secondary" className="justify-self-start" label={t('reset')}
      onClick={() => apply('', new URLSearchParams())} />}
  </>
}
