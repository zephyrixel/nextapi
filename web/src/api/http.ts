import { endpoints } from './generated/endpoints'
import type { components, operations } from './generated/schema'

export type Schema = components['schemas']
export type Action = Schema['Me']['actions'][number]
export type Operation = keyof operations
export type ReadOperation = {
  [Op in Operation]: (typeof endpoints)[Op]['method'] extends 'GET' ? Op : never
}[Operation]

type Body<Op extends Operation> =
  operations[Op] extends { requestBody: { content: { 'application/json': infer Data } } }
    ? { body: Data }
    : { body?: never }

export type Params<Op extends Operation> = operations[Op]['parameters'] & Body<Op>
type Success<Op extends Operation> = Extract<keyof operations[Op]['responses'], 200 | 201 | 202 | 204>
type Json<Response> = Response extends { content: { 'application/json': infer Data } } ? Data : void
export type Output<Op extends Operation> = Json<operations[Op]['responses'][Success<Op>]>

export interface ResponseMeta {
  requestId: string
  revision?: string
  etag?: string
}

export type Result<T, Status extends number = number> =
  | { kind: 'success'; data: T; status: Status; meta: ResponseMeta }
  | { kind: 'rejected'; status: number; error: Schema['ApiError'] }
  | { kind: 'invalid'; status: number; outcome: 'unknown' }
  | { kind: 'network'; outcome: 'not_sent' | 'unknown' }
  | { kind: 'cancelled'; outcome: 'not_sent' | 'unknown' }

export class HttpError extends Error {
  constructor(readonly status: number, message: string) {
    super(message)
  }

  get inaccessible() {
    return [401, 403, 404].includes(this.status)
  }
}

export function requestError(result: Exclude<Result<unknown>, { kind: 'success' }>) {
  if (result.kind === 'rejected') return new HttpError(result.status, result.error.code)
  if (result.kind === 'invalid') return new HttpError(result.status, 'invalid response')
  return new Error(result.kind)
}

export async function request<Op extends Operation>(
  operation: Op,
  params: Params<NoInfer<Op>>,
  signal?: AbortSignal,
): Promise<Result<Output<Op>, Success<Op>>> {
  const endpoint = endpoints[operation]
  const url = new URL(endpoint.path, location.origin)
  for (const [key, value] of Object.entries(params.path ?? {})) {
    url.pathname = url.pathname.replace(encodeURIComponent(`{${key}}`), encodeURIComponent(value))
  }
  for (const [key, value] of Object.entries(params.query ?? {})) {
    if (value !== undefined) url.searchParams.set(key, String(value))
  }
  if (signal?.aborted) return { kind: 'cancelled', outcome: 'not_sent' }
  const headers = new Headers()
  for (const [key, value] of Object.entries(params.header ?? {})) {
    if (value != null) headers.set(key, value)
  }
  headers.set('Accept-Language', document.documentElement.lang || navigator.language)
  if (!signal && headers.has('Idempotency-Key')) signal = AbortSignal.timeout(30_000)
  const init: RequestInit = { method: endpoint.method, headers, signal: signal ?? null }
  if (params.body !== undefined) {
    headers.set('content-type', 'application/json')
    init.body = JSON.stringify(params.body)
  }
  const response = await fetch(url, init).catch(() => undefined)
  if (!response) return { kind: signal?.aborted ? 'cancelled' : 'network', outcome: 'unknown' }

  const { status } = response
  const empty = status === 204 || (status === 202 && !response.headers.has('content-type'))
  const data = empty ? undefined : await response.json().catch(() => undefined)
  if (!empty && data === undefined && signal?.aborted) return { kind: 'cancelled', outcome: 'unknown' }

  const meta: ResponseMeta = { requestId: response.headers.get('x-request-id') ?? '' }
  if (!response.ok) {
    const error: Schema['ApiError'] = typeof data?.error?.code === 'string'
      ? data.error : { code: 'unavailable', message: '', request_id: meta.requestId }
    return { kind: 'rejected', status, error }
  }
  if (!empty && data === undefined) return { kind: 'invalid', status, outcome: 'unknown' }
  const etag = response.headers.get('etag')
  if (etag) meta.etag = etag
  return { kind: 'success', data, status: status as Success<Op>, meta }
}

export async function api<Op extends Operation>(op: Op, params: Params<NoInfer<Op>>, signal?: AbortSignal): Promise<Output<Op>> {
  const result = await request(op, params, signal)
  if (result.kind === 'success') return result.data
  throw requestError(result)
}
