import { useTranslation } from 'react-i18next'
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from '@/shared/ui/primitives/alert-dialog'

export default function CancelDialog({ id, disabled, cancel, close, restoreFocus }: {
  id: string
  disabled: boolean
  cancel: () => void
  close: () => void
  restoreFocus: () => void
}) {
  const { t } = useTranslation('checkout')
  return <AlertDialog open onOpenChange={open => { if (!open) close() }}>
    <AlertDialogContent onCloseAutoFocus={event => { event.preventDefault(); restoreFocus() }}
      className="max-h-[90dvh] w-[calc(100%-2rem)] overflow-y-auto">
      <AlertDialogHeader>
        <AlertDialogTitle>{t('cancel.title', { id })}</AlertDialogTitle>
        <AlertDialogDescription>{t('cancel.description')}</AlertDialogDescription>
      </AlertDialogHeader>
      <AlertDialogFooter>
        <AlertDialogCancel className="min-h-touch">{t('cancel.keep')}</AlertDialogCancel>
        <AlertDialogAction variant="destructive" className="min-h-touch" disabled={disabled} onClick={cancel}>
          {t('cancel.confirm')}
        </AlertDialogAction>
      </AlertDialogFooter>
    </AlertDialogContent>
  </AlertDialog>
}
