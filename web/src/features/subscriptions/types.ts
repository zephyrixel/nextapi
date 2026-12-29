import type { Schema } from '../../api/http'

export interface WalletView {
  balance: Schema['Money']
  held: Schema['Money']
  available: Schema['Money']
  asOf: string
}

export interface Entitlements {
  wallet: WalletView
  active: readonly Schema['Subscription'][]
  platformWindows: readonly Schema['SubscriptionWindow'][]
  nextReset?: string
}

export interface ReferralBalance {
  frozen: Schema['Money']
  transferable: Schema['Money']
  nextRelease?: string
}
