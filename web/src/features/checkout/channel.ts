import { request, type Schema } from '@/api/http'
import { BillingError, knownOrder } from '../orders/public'
import type { PaymentAction } from './types'

function redirect(url: string) {
  const target = new URL(url)
  const local = target.protocol === 'http:' && location.protocol === 'http:' &&
    ['127.0.0.1', '[::1]'].includes(target.hostname)
  if (target.username || target.password || (target.protocol !== 'https:' && !local)) throw new Error()
  location.assign(target.href)
}

function intent(reference: string) {
  const data: unknown = JSON.parse(reference)
  if (!data || typeof data !== 'object' ||
      !('id' in data) || typeof data.id !== 'string' || !data.id ||
      !('currency' in data) || typeof data.currency !== 'string' || !/^[A-Z]{3}$/.test(data.currency) ||
      !('client_secret' in data) || typeof data.client_secret !== 'string' || !data.client_secret ||
      !('live' in data) || typeof data.live !== 'boolean') throw new Error()
  return { id: data.id, currency: data.currency, client_secret: data.client_secret, live: data.live }
}

function paymentAction(action: Schema['OrderView']['next_action']): PaymentAction | null {
  switch (action?.kind) {
    case 'qr_code':
      return typeof action.value === 'string' && action.value &&
        new TextEncoder().encode(action.value).length <= 2900 ? action : null
    case 'wechat_bridge':
      return [action.app_id, action.timestamp, action.nonce, action.package, action.signature]
        .every(value => typeof value === 'string' && value.length > 0) ? action : null
    case 'redirect': return typeof action.url === 'string' && action.url ? action : null
    case 'component': return typeof action.reference === 'string' && action.reference ? action : null
    case 'wechat_authorization': return action
    default: return null
  }
}

export function nextStep(order: Schema['OrderView'], seconds: number) {
  if (!knownOrder(order)) return 'unknown'
  if (order.status !== 'pending') return 'closed'
  if (order.fulfillment !== 'pending' || !Number.isFinite(seconds)) return 'unknown'
  if (seconds <= 0) return 'elapsed'
  if (!order.next_action || order.next_action.kind === 'pending') return 'preparing'
  return paymentAction(order.next_action) ?? 'unknown'
}

export async function launch(
  order: Schema['OrderView'], action: Exclude<PaymentAction, { kind: 'qr_code' }>, signal: AbortSignal,
) {
  function ensureCurrent() {
    signal.throwIfAborted()
    if (!(Date.parse(order.expires_at) > Date.now())) throw new Error()
  }

  ensureCurrent()
  switch (action.kind) {
    case 'redirect':
      return redirect(action.url)
    case 'wechat_authorization': {
      const link = await request('authorizePayment', { path: { id: order.id } }, signal)
      if (link.kind === 'rejected') throw new BillingError(link.status, link.error)
      if (link.kind !== 'success') throw new Error()
      ensureCurrent()
      return redirect(link.data.url)
    }
    case 'wechat_bridge': {
      const bridge = 'WeixinJSBridge' in window && window.WeixinJSBridge
      if (!bridge || typeof bridge !== 'object' || !('invoke' in bridge) || typeof bridge.invoke !== 'function') {
        throw new Error()
      }
      const invoke = bridge.invoke.bind(bridge)
      return new Promise<void>((resolve, reject) => {
        const abort = () => reject(new Error())
        signal.addEventListener('abort', abort, { once: true })
        invoke('getBrandWCPayRequest', {
          appId: action.app_id, timeStamp: action.timestamp, nonceStr: action.nonce,
          package: action.package, signType: 'RSA', paySign: action.signature,
        }, () => {
          signal.removeEventListener('abort', abort)
          resolve()
        })
      })
    }
    case 'component': {
      const data = intent(action.reference)
      if (data.currency !== order.total.currency) throw new Error()
      const { init } = await import('@airwallex/components-sdk')
      ensureCurrent()
      const { payments } = await init({ env: data.live ? 'prod' : 'demo', enabledElements: ['payments'] })
      if (!payments) throw new Error()
      ensureCurrent()
      const back = new URL('/checkout/' + order.id, location.origin).href
      payments.redirectToCheckout({
        env: data.live ? 'prod' : 'sandbox', intent_id: data.id, client_secret: data.client_secret,
        currency: data.currency, successUrl: back, failUrl: back, cancelUrl: back,
      })
    }
  }
}
