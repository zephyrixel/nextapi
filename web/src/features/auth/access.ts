import { HttpError } from '@/api/http'

// These routes are registered for browsers only and have no generated operation.
export function isRecord(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === 'object' && !Array.isArray(value)
}

type Options = { method?: 'GET' | 'POST' | 'DELETE' | 'PUT'; body?: unknown; otp?: string; signal?: AbortSignal }

export async function access(path: string, { method = 'GET', body, otp, signal }: Options = {}): Promise<unknown> {
  const headers = new Headers({ Accept: 'application/json', 'Accept-Language': document.documentElement.lang || navigator.language })
  if (body !== undefined) headers.set('Content-Type', 'application/json')
  if (otp) headers.set('X-Authenticator-Code', otp)
  const response = await fetch('/api/v2/' + path, {
    credentials: 'same-origin', cache: 'no-store', redirect: 'error', method, headers, signal: signal ?? null,
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  })
  if (!response.ok) throw new HttpError(response.status, String(response.status))
  if (response.status === 204) return
  return response.json()
}
