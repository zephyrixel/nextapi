export interface StreamBudget {
  maxEvents: number
  maxBytes: number
  maxEventBytes: number
}

export type StreamState =
  | { kind: 'connecting' }
  | { kind: 'receiving'; callId?: string; bytes: number }
  | { kind: 'ended'; callId: string }
  | { kind: 'interrupted'; callId?: string; outcome: 'unknown' }

export interface Subscription<Event> {
  transport: 'sse' | 'websocket'
  budget: StreamBudget
  state: StreamState
  events: AsyncIterable<Event>
  close(): void
}

export interface StreamClient {
  open<Event>(operation: string, budget: StreamBudget, signal: AbortSignal): Promise<Subscription<Event>>
}
