import type { Action, Schema } from '../../api/http'

export type AuthStep =
  | { step: 'anonymous' }
  | Schema['SessionResult']
  | { step: 'expired' }

export type IdentitySource = 'github' | 'google' | 'linuxdo' | 'wechat' | 'oidc' | 'dingtalk'

export interface PendingIdentity {
  source: IdentitySource
  flowId: string
  expiresAt: string
  choices: readonly ('verify' | 'bind' | 'register')[]
}

export interface DelegationConsent {
  client: string
  actions: readonly Action[]
  resources: readonly string[]
  writeActions: readonly Action[]
  expiresAt: string
}

export type Installation = 'uninitialized' | 'initializing' | 'installed'
