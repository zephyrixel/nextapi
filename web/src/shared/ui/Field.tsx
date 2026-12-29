import type { ReactElement } from 'react'

export interface FieldProps {
  label: string
  hint?: string
  error?: string
  required?: boolean
  control: ReactElement
}

export function Field(_props: FieldProps) {
  return null
}
