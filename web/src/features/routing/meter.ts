import { meters } from '@/api/generated/meters'
import { profiles } from '@/api/generated/profiles'

export const transports: Record<string, string[]> = {
  ...Object.fromEntries(Object.entries(meters).map(([operation, meter]) =>
    [operation, [...meter.transports]])),
  ...Object.fromEntries(Object.entries(profiles).map(([operation, variants]) =>
    [operation, variants.flatMap(profile => [...profile.transports])])),
}

export function meter(operation: string) {
  const { dimension, unit } =
    (Object.hasOwn(meters, operation) ? meters[operation as keyof typeof meters] : meters.chat)
  return { dimension, unit }
}
