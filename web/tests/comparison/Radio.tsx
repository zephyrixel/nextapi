import FormControlLabel from '@mui/material/FormControlLabel'
import MuiRadio from '@mui/material/Radio'
import type { RadioProps } from '../../src/shared/ui/Radio'

export function Radio({ label, name, value, checked, onChange }: RadioProps) {
  return (
    <FormControlLabel
      label={label}
      control={
        <MuiRadio
          name={name}
          value={value}
          checked={checked}
          onChange={onChange}
          sx={{ color: 'var(--text-primary)' }}
        />
      }
    />
  )
}
