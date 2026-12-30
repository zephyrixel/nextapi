import { profiles } from '@/api/generated/profiles'

const additional: Record<string, string[]> = {
  interactions: ['json'], cachedContents: ['json'], web_search: ['json'], alpha_search: ['json'],
  x_search: ['json'], proxy_search: ['json'], tts: ['json'], stt: ['multipart'], realtime: ['ws'], video: ['json'],
}
export const transports: Record<string, string[]> = {
  ...additional,
  ...Object.fromEntries(Object.entries(profiles).map(([operation, variants]) =>
    [operation, variants.flatMap(profile => [...profile.transports])])),
}

export function meter(operation: string) {
  switch (operation) {
    case 'images': return { dimension: 'images', unit: 'image' }
    case 'cachedContents': return { dimension: 'cache_storage', unit: 'token_second' }
    case 'web_search': case 'alpha_search': case 'x_search': case 'proxy_search':
      return { dimension: 'search_success', unit: 'request' }
    case 'tts': return { dimension: 'speech', unit: 'character' }
    case 'stt': return { dimension: 'audio', unit: 'millisecond' }
    case 'realtime': return { dimension: 'realtime_audio', unit: 'millisecond' }
    case 'video': return { dimension: 'video', unit: 'millisecond' }
    default: return { dimension: 'total_tokens', unit: 'token' }
  }
}
