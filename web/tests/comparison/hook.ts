import { useForm } from 'react-hook-form'

export function useAccountFields() {
  const form = useForm({ defaultValues: { platform: '', access: '' } })
  return { ...form.watch(), set: form.setValue }
}
