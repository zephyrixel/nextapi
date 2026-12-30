import { access, isRecord } from './access'

export async function connections(signal: AbortSignal) {
  const data = await access('me/mcp', { signal })
  if (!isRecord(data) || typeof data.endpoint !== 'string' || !Array.isArray(data.connections)) throw new Error('invalid')
  const grants = data.connections.map((item: unknown) => {
    if (!isRecord(item) || typeof item.id !== 'string' || typeof item.name !== 'string'
      || typeof item.redirect_uri !== 'string' || typeof item.expires_at !== 'string'
      || !Array.isArray(item.scopes) || !item.scopes.every(scope => typeof scope === 'string')) throw new Error('invalid')
    return { id: item.id, name: item.name, redirect: item.redirect_uri, expires: item.expires_at, scopes: item.scopes.join(', ') }
  })
  return { endpoint: data.endpoint, grants }
}

// The request cannot preselect tools or provide any authentication fields.
function requestParams(search: string) {
  const params = new URLSearchParams(search)
  const body: Record<string, string> = {}
  for (const field of ['client_id', 'redirect_uri', 'response_type', 'code_challenge', 'code_challenge_method', 'resource', 'scope', 'state']) {
    const values = params.getAll(field)
    if (values.length > 1) throw new Error('duplicate')
    if (values[0] !== undefined) body[field] = values[0]
  }
  return body
}

export async function preview(search: string, signal: AbortSignal) {
  const data = await access('me/mcp/consent', { method: 'POST', body: requestParams(search), signal })
  if (!isRecord(data) || typeof data.client !== 'string' || typeof data.redirect_uri !== 'string'
    || !Array.isArray(data.tools)) throw new Error('invalid')
  const tools = data.tools.map((item: unknown) => {
    if (!isRecord(item) || typeof item.name !== 'string' || typeof item.description !== 'string'
      || !isRecord(item.annotations) || typeof item.annotations.readOnlyHint !== 'boolean') throw new Error('invalid')
    return { name: item.name, description: item.description, readOnly: item.annotations.readOnlyHint,
      sensitive: !item.annotations.readOnlyHint || item.name.startsWith('admin_') }
  })
  return { client: data.client, redirect: data.redirect_uri, tools }
}

export async function decide(search: string, redirect: string, approved: string[], proof?: FormData) {
  const result = await access('me/mcp/consent', {
    method: 'POST', otp: String(proof?.get('otp') ?? ''),
    body: { ...requestParams(search), approved, ...(proof && { password: proof.get('password') }) },
  })
  if (!isRecord(result) || typeof result.location !== 'string') throw new Error('invalid')
  const destination = new URL(result.location)
  const expected = new URL(redirect)
  const local = ['127.0.0.1', '[::1]', 'localhost'].includes(destination.hostname)
  if (destination.origin !== expected.origin || destination.pathname !== expected.pathname
    || destination.username || destination.password || destination.hash
    || !(destination.protocol === 'https:' || (local && destination.protocol === 'http:'))) throw new Error('invalid')
  return destination.href
}
