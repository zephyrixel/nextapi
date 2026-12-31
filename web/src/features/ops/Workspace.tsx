import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { formatInstant } from '@/shared/format'
import { useMatches } from 'react-router'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { Skeleton } from '@/shared/ui/primitives/skeleton'

export function PageHeader({ title, description, action }: { title?: string; description?: ReactNode; action?: ReactNode }) {
  const { t } = useTranslation('workspace')
  const id = useMatches().at(-1)?.id
  return <header className="flex flex-wrap items-center justify-between gap-3 wrap-anywhere">
    <div className="grid gap-1">
      <h1 className="page-title">{title ?? t(`pages.${id}`)}</h1>
      {description && <div className="text-sm text-muted-foreground">{description}</div>}
    </div>
    {action}
  </header>
}

export function Section({ title, children, action }: { title: string; children: ReactNode; action?: ReactNode }) {
  return <section className="panel grid min-w-0 grid-cols-1 content-start gap-4 wrap-anywhere">
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h2 className="text-lg font-semibold">{title}</h2>{action}
    </div>
    {children}
  </section>
}

export function Choices<K extends string>({ label, value, options, onChange }: {
  label: string; value: K; options: readonly (readonly [K, string])[]; onChange: (key: K) => void
}) {
  return <div role="group" aria-label={label} className="flex flex-wrap gap-1 border-b pb-2">
    {options.map(([key, text]) => <button key={key} type="button" aria-pressed={key === value}
      className="min-h-touch rounded-control px-3 text-sm font-medium text-muted-foreground hover:bg-accent aria-pressed:bg-muted aria-pressed:text-foreground aria-pressed:underline aria-pressed:underline-offset-4"
      onClick={() => onChange(key)}>{text}</button>)}
  </div>
}

interface Read {
  isPending: boolean
  isError: boolean
  isFetching: boolean
  error: unknown
  refetch: () => Promise<unknown>
}
export function ReadState({ query, subject }: { query: Read; subject?: string }) {
  const { t } = useTranslation('ops')
  if (query.isError) {
    const message = query.error instanceof Error ? query.error.message : ''
    return <Notice kind="danger" title={t(message === 'forbidden' || message === 'not_found' ? 'inaccessible' : 'app:unavailable')}
      action={<Button intent="secondary" label={subject ? t('retrySubject', { subject }) : t('refresh')} onClick={() => void query.refetch()} />} />
  }
  if (query.isPending) return <Skeleton className="h-12 w-full" role="status"><span className="sr-only">{t('app:loading')}</span></Skeleton>
  return query.isFetching ? <p role="status" className="text-sm text-muted-foreground">{t('app:refreshing')}</p> : null
}

export function Details({ items }: { items: [string, ReactNode][] }) {
  return <dl className="grid min-w-0 gap-2 text-sm wrap-anywhere">
    {items.map(([label, value]) => <div key={label} className="flex flex-wrap justify-between gap-x-4 gap-y-1">
      <dt className="text-muted-foreground">{label}</dt><dd className="text-right tabular-nums">{value ?? '—'}</dd>
    </div>)}
  </dl>
}

export function Clock({ value, timeZone }: { value: string | null | undefined; timeZone?: 'UTC' }) {
  const { i18n } = useTranslation()
  if (!value || !Number.isFinite(Date.parse(value))) return <>—</>
  return <time dateTime={value} className="tabular-nums">{formatInstant(value, i18n.language, timeZone)}</time>
}

export function Metric({ label, children }: { label: string; children: ReactNode }) {
  return <div className="grid min-w-0 content-start gap-1 border-l-2 pl-3 wrap-anywhere">
    <span className="text-sm text-muted-foreground">{label}</span>
    <strong className="text-xl font-semibold tabular-nums">{children ?? '—'}</strong>
  </div>
}

export function LoadMore({ cursor, next, back }: { cursor?: string | null | undefined; next: (cursor: string) => void; back?: (() => void) | undefined }) {
  const { t } = useTranslation('ops')
  return (cursor || back) && <div className="flex flex-wrap justify-end gap-2">
    {back && <Button intent="secondary" label={t('firstPage')} onClick={back} />}
    {cursor && <Button intent="secondary" label={t('nextPage')} onClick={() => next(cursor)} />}
  </div>
}
