import { useMutation } from '@tanstack/react-query'
import { outcomeUnknown, readCommit } from '@/api/commands'
import { request, type Schema } from '@/api/http'

type Change = { action: 'rename'; profile: Schema['Profile'] } | { action: 'unlink'; provider: string; otp: string }

export function useProfileCommand(refresh: () => void) {
  return useMutation({
    gcTime: 0, retry: false,
    mutationFn: async (change: Change) => {
      const id = crypto.randomUUID()
      const header = { 'Idempotency-Key': id }
      const result = change.action === 'rename'
        ? await request('updateProfile', { header, body: change.profile })
        : await request('unlinkIdentity', {
          path: { provider: change.provider },
          header: { ...header, ...(change.otp && { 'X-Authenticator-Code': change.otp }) },
        })
      if (result.kind === 'success') return
      if (result.kind === 'rejected' && !outcomeUnknown(result)) throw new Error(result.error.code)
      if (!await readCommit(id, change.action)) throw new Error('unknown')
    },
    onSettled: refresh,
  })
}
