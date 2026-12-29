import { useTranslation } from 'react-i18next'
import { Dialog } from '../../shared/ui/Dialog'
import { Button } from '../../shared/ui/Button'
import { Field } from '../../shared/ui/Field'
import { useCapacity } from './useCapacity'
import type { Account } from './pages'

interface EditorProps {
  single: boolean
  rows: Account[]
  revisions: ReadonlyMap<string, string>
  apply: (ids: Set<string>, value: number) => void
  close: () => void
}

export default function Editor({ single, rows, revisions, apply, close }: EditorProps) {
  const { t } = useTranslation('accounts')
  const { value, change } = useCapacity(single ? String(rows[0]?.capacity) : '16')
  const capacity = Number(value)
  const valid = /^\d+$/.test(value) && capacity >= 1 && capacity <= 128
  const preview = rows.map((row) => ({
    row,
    error: row.paused ? t('readonly') : revisions.get(row.id) !== String(row.revision) ? t('stale') : '',
  }))
  const accepted = new Set(preview.filter((item) => !item.error).map(({ row }) => row.id))
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) close()
      }}
      title={single ? t('editName', { name: rows[0]?.name }) : t('batch')}
      description={t('hint')}
    >
      <form
        className="grid gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          if (valid && accepted.size) apply(accepted, capacity)
        }}
      >
        <Field
          label={t('capacity')}
          required
          error={valid ? '' : t('limit')}
          control={
            <input
              className="control"
              inputMode="numeric"
              value={value}
              onChange={(e) => change(e.target.value)}
            />
          }
        />
        {!single && (
          <ul className="divide-y divide-subtle" aria-live="polite">
            {preview.map(({ row, error }) => (
              <li key={row.id} className="flex flex-wrap justify-between gap-2 py-2">
                {row.name}
                {error ? (
                  <span className="text-danger">{error}</span>
                ) : (
                  <span className="tabular-nums">
                    {row.capacity} → {valid ? capacity : '…'}
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          <Button label={t('cancel')} intent="secondary" onClick={close} />
          <Button
            label={t(single ? 'save' : 'apply')}
            type="submit"
            intent="primary"
            disabled={!valid || !accepted.size}
          />
        </div>
      </form>
    </Dialog>
  )
}
