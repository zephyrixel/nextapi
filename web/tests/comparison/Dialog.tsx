import MuiDialog from '@mui/material/Dialog'
import DialogTitle from '@mui/material/DialogTitle'
import DialogContent from '@mui/material/DialogContent'
import DialogContentText from '@mui/material/DialogContentText'
import type { DialogProps } from '../../src/shared/ui/Dialog'

export function Dialog({ title, description, open, onOpenChange, children }: DialogProps) {
  return (
    <MuiDialog open={open} onClose={() => onOpenChange(false)} aria-labelledby="edit-title">
      <DialogTitle id="edit-title">{title}</DialogTitle>
      <DialogContent>
        <DialogContentText sx={{ mb: 3 }}>{description}</DialogContentText>
        {children}
      </DialogContent>
    </MuiDialog>
  )
}
