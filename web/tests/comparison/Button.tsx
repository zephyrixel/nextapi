import MuiButton from '@mui/material/Button'
import type { ButtonProps } from '../../src/shared/ui/Button'

export function Button({
  label,
  intent,
  busy,
  type = 'button',
  disabled,
  tabIndex = 0,
  className = '',
  style = {},
  ...props
}: ButtonProps) {
  return (
    <MuiButton
      {...props}
      tabIndex={tabIndex}
      className={className}
      style={style}
      type={type}
      disabled={Boolean(disabled)}
      loading={busy ?? false}
      variant={intent === 'secondary' ? 'outlined' : 'contained'}
      color={intent === 'danger' ? 'error' : 'primary'}
      sx={{
        minHeight: 44,
        textTransform: 'none',
        color: intent === 'secondary' ? 'var(--foreground)' : 'var(--primary-foreground)',
        backgroundColor: intent === 'secondary' ? 'var(--muted)' : 'var(--primary)',
        borderColor: 'var(--input)',
      }}
    >
      {label}
    </MuiButton>
  )
}
