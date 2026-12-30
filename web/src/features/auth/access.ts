// Browser-only endpoints share the control session. Never persist responses or
// include server error details in client-side exceptions.
export async function access<T = void>(path: string, method = 'GET', body?: unknown, otp?: string): Promise<T> {
  const headers = new Headers({ Accept: 'application/json' })
  if (body !== undefined) headers.set('Content-Type', 'application/json')
  if (otp) headers.set('X-Authenticator-Code', otp)
  const response = await fetch('/api/v2/' + path, {
    credentials: 'same-origin', cache: 'no-store', redirect: 'error', method, headers,
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  })
  if (!response.ok) throw new Error(String(response.status))
  return response.status === 204 ? undefined as T : response.json()
}
