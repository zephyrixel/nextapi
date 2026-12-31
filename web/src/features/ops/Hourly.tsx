import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Clock, Records, Section } from './admin'

const lines = [
  ['p50_ms', 'P50', 'text-chart-1', ''],
  ['p95_ms', 'P95', 'text-chart-2', '7 4'],
  ['p99_ms', 'P99', 'text-foreground', '2 4'],
] as const

function Plot({ start, end, peak, children }: { start: number; end: number; peak: number; children: ReactNode }) {
  const { i18n } = useTranslation()
  const tick = (time: number) => new Date(time).toISOString().slice(5, 16).replace('T', ' ')
  const scale = new Intl.NumberFormat(i18n.language, { notation: 'compact', maximumFractionDigits: 1 })
  return <div className="grid grid-cols-[auto_minmax(0,1fr)] items-stretch gap-x-2 text-xs text-muted-foreground tabular-nums">
    <div className="flex flex-col items-end justify-between py-1">
      <span title={String(peak)}>{scale.format(peak)}</span><span>0</span>
    </div>
    <svg viewBox="0 0 480 150" preserveAspectRatio="none" className="h-36 w-full text-foreground" aria-hidden="true">
      <path d="M0 12H480 M0 72H480 M0 132H480" stroke="currentColor" strokeOpacity=".25" />
      {children}
    </svg>
    <span className="text-right">UTC</span>
    <div className="flex flex-wrap justify-between gap-1">
      <span>{tick(start)}</span>{start !== end && <span>{tick(end)}</span>}
    </div>
  </div>
}

export function Hourly({ data }: { data: Schema['TrafficView'] }) {
  const { t } = useTranslation('ops')
  const hours = [...data.hours].sort((a,b) => Date.parse(a.hour) - Date.parse(b.hour))
  const peak = Math.max(0, ...hours.map(h => h.requests))
  const maxCalls = Math.max(peak, 1)
  const maxMs = Math.max(0, ...hours.flatMap(h => lines.map(([key]) => h[key] ?? 0)))
  const start = Date.parse(hours[0]?.hour ?? '')
  const end = Date.parse(hours.at(-1)?.hour ?? '')
  const x = (h: Schema['Hourly']) => 12 + 456 * (Date.parse(h.hour) - start) / Math.max(3600000, end - start)
  const y = (value: number) => 132 - value * 120 / Math.max(1, maxMs)
  const failures = hours.reduce((sum, h) => sum + h.failed, 0)
  return <Section title={t('requests') + ' · ' + data.total + ' / ' + data.charged + ' USD'}>
    {hours.length > 0 && <div className="grid min-w-0 grid-cols-1 gap-6 lg:grid-cols-2">
      <figure className="grid min-w-0 content-start gap-2">
        <figcaption className="flex flex-wrap gap-3">
          <span className="text-chart-1">{t('requestCount')} · {data.total}</span>
          <span className="text-chart-2">{t('failures')} · {failures}</span>
        </figcaption>
        <Plot start={start} end={end} peak={maxCalls}>
          {hours.map(h => <g key={h.hour}>
            <rect x={x(h) - 7} width={8} y={132 - h.requests * 120 / maxCalls} height={h.requests * 120 / maxCalls} className="fill-chart-1" />
            <rect x={x(h) + 2} width={5} y={132 - h.failed * 120 / maxCalls} height={h.failed * 120 / maxCalls} className="fill-chart-2" />
          </g>)}
        </Plot>
        <p className="text-sm text-muted-foreground">{t('peak', { count: peak })}</p>
      </figure>
      <figure className="grid min-w-0 content-start gap-2">
        <figcaption>{t('latencies')} · ms</figcaption>
        <Plot start={start} end={end} peak={Math.max(1, maxMs)}>
          {lines.map(([key, , color, dash]) => <g key={key} className={color} stroke="currentColor">
            {hours.map((h, i) => {
              const value = h[key]
              if (value == null) return null
              const last = hours[i - 1]
              const prior = last?.[key]
              return <g key={h.hour}>
                {last && prior != null && Date.parse(h.hour) - Date.parse(last.hour) === 3600000 &&
                  <line x1={x(last)} x2={x(h)} y1={y(prior)} y2={y(value)} strokeWidth={2} strokeDasharray={dash} />}
                {key === 'p50_ms' ? <circle cx={x(h)} cy={y(value)} r="2.5" fill="currentColor" />
                  : <rect x={x(h) - 2} y={y(value) - 2} width="4" height="4" fill="currentColor"
                    transform={key === 'p95_ms' ? `rotate(45 ${x(h)} ${y(value)})` : undefined} />}
              </g>
            })}
          </g>)}
        </Plot>
        <p className="flex flex-wrap gap-4 text-sm">{lines.map(([key, label, color], i) =>
          <span className={color} key={key}>{['●','◆','■'][i]} {label} · {hours.at(-1)?.[key] ?? '—'} ms</span>)}</p>
      </figure>
    </div>}
    <Records caption={t('byHour')} rows={hours} getRowId={h => h.hour} pageSize={6} columns={[
      { header: t('time'), cell: ({ row }) => <Clock value={row.original.hour} timeZone="UTC" /> },
      { header: t('requestCount'), accessorKey: 'requests' }, { header: t('failures'), accessorKey: 'failed' },
      ...lines.map(([key, label]) => ({ header: label + ' (ms)', accessorFn: (h: Schema['Hourly']) => h[key] ?? '—' })),
    ]} />
  </Section>
}
