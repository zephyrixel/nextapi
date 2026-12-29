export interface RadioProps {
  name: string
  checked: boolean
  onChange: () => void
  label: string
  value: string
}

export function Radio({ label, ...input }: RadioProps) {
  return (
    <label className="flex min-h-touch cursor-pointer items-center gap-3 rounded-control border border-control px-4 py-3 has-checked:border-action">
      <input type="radio" {...input} />
      {label}
    </label>
  )
}
