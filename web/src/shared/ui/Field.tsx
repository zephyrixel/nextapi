import { cloneElement, useId, type ComponentProps, type ReactElement } from 'react'

type ControlProps = Pick<ComponentProps<'input'>, 'id' | 'aria-describedby' | 'aria-invalid' | 'required'>

export interface FieldProps {
  label: string
  hint?: string
  error?: string
  required?: boolean
  control: ReactElement<ControlProps>
}

export function Field({ label, hint, error, required, control }: FieldProps) {
  const generated = useId()
  const id = control.props.id || generated
  const isRequired = required ?? control.props.required
  const description = [
    control.props['aria-describedby'],
    hint && `${id}-hint`,
    error && `${id}-error`,
  ].filter(Boolean).join(' ')

  return (
    <div className="grid gap-1">
      <label htmlFor={id} className="font-medium">
        {label}{isRequired && <span aria-hidden="true" className="text-danger"> *</span>}
      </label>
      {cloneElement(control, {
        id,
        required: isRequired,
        'aria-describedby': description || undefined,
        'aria-invalid': error ? true : control.props['aria-invalid'],
      })}
      {hint && <p id={`${id}-hint`} className="text-sm text-muted-foreground">{hint}</p>}
      {error && <p id={`${id}-error`} className="text-sm text-danger">{error}</p>}
    </div>
  )
}
