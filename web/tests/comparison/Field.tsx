import TextField from '@mui/material/TextField'
import type { FieldProps } from '../../src/shared/ui/Field'

export function Field({ label, hint, error, required, control }: FieldProps) {
  return (
    <TextField
      fullWidth
      label={label}
      required={Boolean(required)}
      helperText={error || hint}
      error={!!error}
      slotProps={{
        htmlInput: control.props,
        input: { sx: { color: 'var(--text-primary)' } },
        inputLabel: { shrink: true, sx: { color: 'var(--text-secondary)' } },
      }}
    />
  )
}
