import { useForm, useStore } from '@tanstack/react-form'

export function useAccountFields() {
  const form = useForm({ defaultValues: { platform: '', access: '' } })
  const values = useStore(form.store, state => state.values)
  return { ...values, set: form.setFieldValue }
}
