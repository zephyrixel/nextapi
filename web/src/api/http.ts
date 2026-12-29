import type { endpoints } from './generated/endpoints'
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
  | { kind: 'network'; outcome: 'not_sent' | 'unknown' }
  | { kind: 'cancelled'; outcome: 'not_sent' | 'unknown' }

export function request<Op extends Operation>(
  _operation: Op,
  _params: Params<NoInfer<Op>>,
  _signal: AbortSignal,
): Promise<Result<Output<Op>, Success<Op>>> {
  throw new Error('Not implemented')
}
