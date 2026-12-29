import { useForm, useStore } from '@tanstack/react-form'

export function useCapacity(initial: string) {
  const form = useForm({ defaultValues: { capacity: initial } })
  const value = useStore(form.store, (state) => state.values.capacity)
  return { value, change: (next: string) => form.setFieldValue('capacity', next) }
}
