import { useController, useForm } from 'react-hook-form'

export function useCapacity(initial: string) {
  const { control } = useForm({ defaultValues: { capacity: initial } })
  const { field } = useController({ control, name: 'capacity' })
  return { value: field.value, change: field.onChange }
}
