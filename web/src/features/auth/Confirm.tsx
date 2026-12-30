import { useTranslation } from 'react-i18next'
import { Button } from '@/shared/ui/Button'
import {
  AlertDialog, AlertDialogTrigger, AlertDialogContent, AlertDialogHeader, AlertDialogTitle,
  AlertDialogDescription, AlertDialogFooter, AlertDialogCancel, AlertDialogAction,
} from '@/shared/ui/primitives/alert-dialog'

export function Confirm({ label, description, busy, onConfirm }: {
  label: string; description: string; busy: boolean; onConfirm: () => void
}) {
  const { t } = useTranslation('auth')
  return <AlertDialog>
    <AlertDialogTrigger asChild><Button intent="danger" label={label} disabled={busy} /></AlertDialogTrigger>
    <AlertDialogContent>
      <AlertDialogHeader>
        <AlertDialogTitle>{label}</AlertDialogTitle>
        <AlertDialogDescription>{description}</AlertDialogDescription>
      </AlertDialogHeader>
      <AlertDialogFooter>
        <AlertDialogCancel>{t('cancel')}</AlertDialogCancel>
        <AlertDialogAction variant="destructive" disabled={busy} onClick={onConfirm}>{label}</AlertDialogAction>
      </AlertDialogFooter>
    </AlertDialogContent>
  </AlertDialog>
}
