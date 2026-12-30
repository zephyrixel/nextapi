import type { Schema } from '@/api/http'
import { access, isRecord } from './access'

export const canSignIn = typeof globalThis.PublicKeyCredential?.parseRequestOptionsFromJSON === 'function'
export const canRegister = typeof globalThis.PublicKeyCredential?.parseCreationOptionsFromJSON === 'function'

function parseFlow(result: unknown) {
  if (!isRecord(result) || typeof result.flow !== 'string' || !isRecord(result.options)
    || !isRecord(result.options.publicKey)) {
    throw new Error('invalid')
  }
  return { flow: result.flow, options: result.options.publicKey }
}

// Validate the outer shape here. Native WebAuthn JSON parsers handle the
// browser-specific extension fields and binary conversions.
function creation(value: Record<string, unknown>): value is Record<string, unknown> & PublicKeyCredentialCreationOptionsJSON {
  return isRecord(value.rp) && typeof value.rp.name === 'string' && isRecord(value.user)
    && typeof value.user.id === 'string' && typeof value.user.name === 'string'
    && typeof value.user.displayName === 'string' && Array.isArray(value.pubKeyCredParams)
    && typeof value.challenge === 'string'
}

type PasskeyResult = Extract<Schema['SessionResult'], { step: 'challenge' }> | 'authenticated'

export async function signIn(form: FormData): Promise<PasskeyResult> {
  const { flow, options } = parseFlow(await access('passkeys/login', {
    method: 'POST', body: { name: form.get('name'), terms_revision: form.get('terms_revision') },
  }))
  if (typeof options.challenge !== 'string') throw new Error('invalid')
  const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON({ ...options, challenge: options.challenge })
  const credential = await navigator.credentials.get({ publicKey })
  if (!credential) throw new Error('cancelled')
  const result = await access('passkeys/finish', { method: 'POST', body: { flow, credential } })
  // The callback reads currentUser. Do not retain a second copy of the user here.
  if (isRecord(result) && result.step === 'authenticated' && isRecord(result.user)) return result.step
  if (isRecord(result) && result.step === 'challenge' && typeof result.flow_id === 'string') {
    return { step: 'challenge', flow_id: result.flow_id }
  }
  throw new Error('invalid')
}

export async function register(name: string, otp: string) {
  const { flow, options } = parseFlow(await access('me/passkeys/register', { method: 'POST', otp }))
  if (!creation(options)) throw new Error('invalid')
  const publicKey = PublicKeyCredential.parseCreationOptionsFromJSON(options)
  const credential = await navigator.credentials.create({ publicKey })
  if (!credential) throw new Error('cancelled')
  return access('me/passkeys/finish', { method: 'POST', body: { flow, name, credential } })
}

export async function devices(signal: AbortSignal) {
  const data = await access('me/passkeys', { signal })
  if (!Array.isArray(data)) throw new Error('invalid')
  return data.map((item: unknown) => {
    if (!isRecord(item) || typeof item.name !== 'string' || typeof item.id !== 'string' || typeof item.rp !== 'string'
      || typeof item.matches_site !== 'boolean' || (item.used_at !== null && typeof item.used_at !== 'string')) {
      throw new Error('invalid')
    }
    return { id: item.id, name: item.name, rp: item.rp, matches: item.matches_site, used: item.used_at }
  })
}
