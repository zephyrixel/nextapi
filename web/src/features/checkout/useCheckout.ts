import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { request } from '@/api/http'
import { BillingError, knownOrder, orderKey, useOrder } from '../orders/public'
import { launch, nextStep } from './channel'

type Task = 'pay' | 'confirm' | 'cancel'

function useCountdown(deadline: number, refresh: () => void) {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (!Number.isFinite(deadline)) return
    let timer: number
    function tick() {
      window.clearTimeout(timer)
      if (document.hidden) return
      const current = Date.now()
      setNow(current)
      if (current < deadline) timer = window.setTimeout(tick, Math.min(1000, deadline - current))
      else refresh()
    }
    tick()
    document.addEventListener('visibilitychange', tick)
    return () => {
      window.clearTimeout(timer)
      document.removeEventListener('visibilitychange', tick)
    }
  }, [deadline, refresh])

  return Math.max(0, Math.ceil((deadline - now) / 1000))
}

export function useCheckout(id: string) {
  const client = useQueryClient()
  const [task, setTask] = useState<Task>()
  const [attemptError, setAttemptError] = useState<{ task: Task; error: Error }>()
  const active = useRef<AbortController | null>(null)
  const { data, error, isPending, isFetching, refetch } = useOrder(id, !task)
  const pending = data?.status === 'pending'
  const deadline = pending ? Date.parse(data.expires_at) : NaN
  const seconds = useCountdown(deadline, refetch)
  const failure = pending ? attemptError : undefined
  const step = data && !error && !failure ? nextStep(data, seconds) : 'closed'
  const action = typeof step === 'object' ? step : null
  const canConfirm = !!action || step === 'preparing'

  useEffect(() => () => active.current?.abort(), [])

  async function run(next: Task) {
    if (!data || active.current || isFetching || error || !knownOrder(data)) return
    if (!canConfirm || Date.now() >= deadline || (next !== 'confirm' && !action)) {
      await refetch()
      return
    }
    const controller = new AbortController()
    active.current = controller
    setTask(next)
    setAttemptError(undefined)
    const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(60_000)])
    let readBack = true
    try {
      if (next === 'pay') {
        if (!action || action.kind === 'qr_code') return
        await launch(data, action, signal)
      } else {
        const operation = next === 'confirm' ? 'confirmOrder' : 'cancelOrder'
        const result = await request(operation, { path: { id } }, signal)
        if (result.kind === 'rejected') throw new BillingError(result.status, result.error)
        if (result.kind !== 'success' || result.data?.id !== id || !result.data.total) throw new Error()
        signal.throwIfAborted()
        await client.cancelQueries({ queryKey: orderKey(id) })
        signal.throwIfAborted()
        client.setQueryData(orderKey(id), result.data)
        readBack = false
      }
    } catch (reason) {
      if (!controller.signal.aborted) {
        if (reason instanceof BillingError && reason.inaccessible) client.setQueryData(orderKey(id), null)
        setAttemptError({ task: next, error: reason instanceof BillingError ? reason : new Error() })
      }
    } finally {
      // A provider callback is only a reason to read. Never infer payment from it.
      if (readBack && !controller.signal.aborted) await refetch()
      if (!controller.signal.aborted) {
        active.current = null
        setTask(undefined)
      }
    }
  }

  return {
    order: data, error, isPending, isFetching, seconds, task, action, failure, canConfirm,
    hint: typeof step === 'string' && step !== 'closed' ? step : null,
    pay: () => void run('pay'),
    cancel: () => void run('cancel'),
    verify() {
      if (canConfirm) void run('confirm')
      else void refetch().then(result => { if (result.isSuccess) setAttemptError(undefined) })
    },
  }
}
