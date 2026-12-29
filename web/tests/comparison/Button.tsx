import MuiButton from '@mui/material/Button'
import type { ButtonProps } from '../../src/shared/ui/Button'

export function Button({
  label,
  intent,
  busy,
  type = 'button',
  disabled,
  onClick,
  'aria-label': name,
}: ButtonProps) {
  return (
    <MuiButton
      aria-label={name}
      type={type}
      disabled={Boolean(disabled)}
      onClick={onClick}
      loading={busy ?? false}
      variant={intent === 'secondary' ? 'outlined' : 'contained'}
      color={intent === 'danger' ? 'error' : 'primary'}
      sx={{
        minHeight: 44,
        textTransform: 'none',
        color: intent === 'secondary' ? 'var(--action-primary)' : '#fff',
      }}
    >
      {label}
    </MuiButton>
  )
}
