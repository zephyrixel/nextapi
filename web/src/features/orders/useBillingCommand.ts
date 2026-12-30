import { useEffect, useRef, useState } from 'react'
import { request, type Result, type Schema } from '@/api/http'
import { validId } from './order'
import { BillingError } from './queries'

type Operation = 'place' | 'redeem_voucher' | 'refund_request'
type Submit = (key: string, signal: AbortSignal) => Promise<Result<Schema['Reference']>>
type State =
  | { kind: 'idle' }
  | { kind: 'sending' | 'checking' | 'unknown'; key: string }
  | { kind: 'rejected'; key: string; error: BillingError }
  | { kind: 'committed'; id: string }

// Never retain a voucher, a refund draft or a checkout action in mutation variables.
// Only a definitive rejection allows editing. An ambiguous write can only be read back.
export function useBillingCommand(operation: Operation, onCommit?: () => void) {
  const [state, setState] = useState<State>({ kind: 'idle' })
  const active = useRef<AbortController | null>(null)
  useEffect(() => () => active.current?.abort(), [])

  function commit(id: string) {
    setState({ kind: 'committed', id })
    onCommit?.()
  }

  async function verify(key: string, controller: AbortController) {
    setState({ kind: 'checking', key })
    const result = await request('getOperation', { path: { id: key }, query: { operation } },
      AbortSignal.any([controller.signal, AbortSignal.timeout(15_000)]))
    if (controller.signal.aborted) return
    if (result.kind === 'success' && result.data?.id === key && result.data.operation === operation &&
        result.data.status === 'committed' && validId(result.data.resource?.id)) {
      commit(result.data.resource.id)
    } else {
      setState({ kind: 'unknown', key })
      active.current = null
    }
  }

  async function submit(send: Submit) {
    if (active.current || (state.kind !== 'idle' && state.kind !== 'rejected')) return
    const key = state.kind === 'rejected' ? state.key : crypto.randomUUID()
    const controller = new AbortController()
    active.current = controller
    setState({ kind: 'sending', key })
    const result = await send(key, AbortSignal.any([controller.signal, AbortSignal.timeout(30_000)]))
    if (controller.signal.aborted) return
    if (result.kind === 'success' && validId(result.data?.id)) {
      commit(result.data.id)
    } else if (result.kind === 'rejected' && result.status < 500 && result.status !== 408) {
      active.current = null
      setState({ kind: 'rejected', key, error: new BillingError(result.status, result.error) })
    } else if ((result.kind === 'network' || result.kind === 'cancelled') && result.outcome === 'not_sent') {
      active.current = null
      setState({ kind: 'rejected', key, error: new BillingError(0) })
    } else {
      await verify(key, controller)
    }
  }

  function check() {
    if (active.current || state.kind !== 'unknown') return
    const controller = new AbortController()
    active.current = controller
    void verify(state.key, controller)
  }

  return {
    state, submit, check,
    error: state.kind === 'rejected' ? state.error : null,
    locked: state.kind !== 'idle' && state.kind !== 'rejected',
    edit() {
      if (state.kind === 'rejected' && !active.current) setState({ kind: 'idle' })
    },
  }
}
