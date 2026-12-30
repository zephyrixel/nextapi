import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate } from 'react-router'
import { request } from '@/api/http'
import { useIntegrations } from '@/api/integrations'
import { Button } from '@/shared/ui/Button'
import { Notice } from '@/shared/ui/Notice'
import { CommandFeedback, Loading, Problem } from './Feedback'
import { Method, quoteKey, Summary, validOffer } from './Quote'
import { useBillingCommand } from './useBillingCommand'

export function Products() {
  const { t } = useTranslation('orders')
  const { data, error, isFetching, isPending, refetch } = useIntegrations()
  const [selection, setSelection] = useState<string>()
  const place = useBillingCommand('place')
  const methods = data?.methods ?? []
  const selected = methods.find(offer => quoteKey(offer) === selection && validOffer(offer))
  const changed = place.error?.status === 409 ||
    ['unsatisfied', 'revision_mismatch', 'precondition_required'].includes(place.error?.issue?.code ?? '')

  useEffect(() => {
    if (changed) {
      setSelection(undefined)
      void refetch()
    }
  }, [changed, refetch])

  if (place.state.kind === 'committed') return <Navigate replace to={'/checkout/' + place.state.id} />

  function create() {
    if (!selected || isFetching || error || changed) return
    const { method, product_id, product_revision } = selected
    void place.submit((key, signal) => request('createOrder', {
      header: { 'Idempotency-Key': key }, body: { method, product_id, product_revision },
    }, signal))
  }

  return <section className="grid min-w-0 gap-6">
    <header className="flex flex-wrap items-center justify-between gap-3">
      <div className="grid gap-1">
        <h1 className="page-title">{t('buy')}</h1>
        <p className="text-muted-foreground">{t('choose')}</p>
      </div>
      <Link to="/wallet">{t('wallet')}</Link>
    </header>
    {isPending && <Loading />}
    {error && <Problem error={error} retry={() => void refetch()} />}
    {!isPending && !error && !methods.length && <Notice kind="info" title={t('empty')}
      action={<Button intent="secondary" busy={isFetching} label={t('retry')} onClick={() => void refetch()} />} />}
    <div className="grid min-w-0 items-start gap-6 md:grid-cols-[minmax(0,3fr)_minmax(17rem,2fr)]">
      {!!methods.length && <fieldset className="grid min-w-0 gap-3" disabled={place.locked || isFetching || !!error}>
        <legend className="mb-3 text-lg font-semibold">{t('options')}</legend>
        {methods.map(offer => <Method key={quoteKey(offer)} offer={offer}
          selected={offer === selected} choose={() => { place.edit(); setSelection(quoteKey(offer)) }} />)}
      </fieldset>}
      {(methods.length > 0 || place.state.kind !== 'idle') && <aside className="panel grid min-w-0 gap-4">
        <h2 className="text-lg font-semibold">{t('summary')}</h2>
        {selected ? <Summary offer={selected} /> :
          <p className="text-muted-foreground">{t(selection ? 'changed' : 'selectFirst')}</p>}
        <CommandFeedback command={place} message={t(changed ? 'changed' : 'placeFailed')} />
        <Button label={t('confirm')} intent="primary" onClick={create}
          disabled={!selected || changed || isFetching || !!error || place.locked} busy={place.state.kind === 'sending'} />
      </aside>}
    </div>
  </section>
}
