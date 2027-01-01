import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { Schema } from '@/api/http'
import { Command, ReadState, Records, Section, useResource } from '@/features/ops/admin'
import { Field } from '@/shared/ui/Field'
import { Input } from '@/shared/ui/primitives/input'
import { allowsRetry, ErrorRules } from './ErrorRules'
import { Preview, TargetFields } from './Preview'

export default function Channel({ group }: { group: Schema['GroupView'] }) {
  const { t } = useTranslation('routing')
  const path = { id: group.id }
  const plan = useResource('getDispatch', { path })
  const [model, setModel] = useState(group.models[0] ?? '')
  const [operation, setOperation] = useState('chat')
  const [rebuilt, setRebuilt] = useState<number>()
  const candidates = useResource('scopedCandidates', { query: { group_id: group.id, model } }, !!model)
  return <>
    <div className="grid items-start gap-4 lg:grid-cols-2">
      <Section title={t('channels')}>
        <ReadState query={plan} />
        {plan.data && <Command key={plan.data.revision} op="setDispatch" label={t('save')} action="dispatch"
          invalidate={['getDispatch', 'scopedCandidates']} params={(data, header) => {
            const min_margin_bps = Number(data.get('min_margin_bps'))
            const buffer_bps = Number(data.get('buffer_bps'))
            if (!plan.data || min_margin_bps + buffer_bps > 10000) return null
            const rules = data.getAll('cause').map(String).flatMap(cause => {
              const public_status = Number(data.get('status-' + cause))
              const retry = Number(data.get('retry-' + cause))
              return public_status ? [{ cause, public_status, ...retry && allowsRetry(public_status) && { retry_seconds: retry } }] : []
            })
            return { path, header, body: { revision: plan.data.revision, min_margin_bps, buffer_bps, rules,
              oauth_only: data.has('oauth_only'), antigravity_only: data.has('antigravity_only'),
              privacy_providers: data.has('privacy') ? String(data.get('providers')).split(/[,\s]+/).filter(Boolean) : null,
            } }
          }}>
          <Field label={t('margin')} control={<Input type="number" name="min_margin_bps" required min={0} max={10000} defaultValue={plan.data.min_margin_bps} />} />
          <Field label={t('buffer')} hint={t('hint')} control={<Input type="number" name="buffer_bps" required min={0} max={10000} defaultValue={plan.data.buffer_bps} />} />
          <label><input type="checkbox" name="oauth_only" defaultChecked={plan.data.oauth_only} /> {t('oauthOnly')}</label>
          <label><input type="checkbox" name="antigravity_only" defaultChecked={plan.data.antigravity_only} /> {t('dedicated')}</label>
          <label><input type="checkbox" name="privacy" defaultChecked={plan.data.privacy_providers != null} /> {t('privacy')}</label>
          <Field label={t('approved')} hint={t('approvedHint')} control={<Input name="providers" defaultValue={plan.data.privacy_providers?.join(', ')} />} />
          <ErrorRules rules={plan.data.rules} />
        </Command>}
      </Section>
      <Section title={t('preview')}>
        <TargetFields models={group.models} model={model} operation={operation} setOperation={setOperation} setModel={setModel} />
        {model && <Preview key={JSON.stringify([model, operation, plan.data?.revision, rebuilt])} op="previewRoute" group={group.id} model={model} operation={operation} />}
      </Section>
    </div>
    {model && <Section title={t('candidates')}>
      <ReadState query={candidates} />
      {candidates.data && <Records rows={candidates.data} caption={group.name + ' · ' + model} getRowId={c => c.account_id} columns={[
        { header: t('account'), accessorKey: 'account_id' }, { header: t('platform'), accessorKey: 'platform' },
        { header: t('capacity'), accessorFn: c => c.active + ' / ' + c.ceiling }, { header: t('proxy'), accessorFn: c => c.proxy ?? '—' },
      ]} />}
      <Command op="rebuildCandidates" label={t('rebuild')} confirm={t('allCandidates')} params={() => ({})}
        invalidate={['scopedCandidates']} onDone={setRebuilt} />
      {rebuilt != null && <p role="status">{t('rebuilt')} · {rebuilt}</p>}
    </Section>}
  </>
}
