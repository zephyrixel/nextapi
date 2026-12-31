import { useState } from 'react'
import { useBeforeUnload, useBlocker, useLocation } from 'react-router'

type Prompt = { kind: 'draft' | 'selection'; proceed: () => void }

// Local actions and browser navigation share one decision. Only the former
// need a stored continuation, the router owns its pending destination.
export function useAccountGuard(dirty: boolean, selected: boolean, clear: () => void) {
  const location = useLocation()
  const [prompt, setPrompt] = useState<Prompt>()
  const blocker = useBlocker(({ currentLocation, nextLocation }) =>
    currentLocation.pathname !== nextLocation.pathname ? dirty : selected && currentLocation.search !== nextLocation.search)
  const pending: Prompt | undefined = blocker.state === 'blocked' ? {
    kind: blocker.location.pathname === location.pathname ? 'selection' : 'draft',
    proceed: blocker.proceed,
  } : prompt
  useBeforeUnload(event => {
    if (dirty) { event.preventDefault(); event.returnValue = true }
  })

  function request(kind: Prompt['kind'], proceed: () => void) {
    if (kind === 'draft' ? dirty : selected) setPrompt({ kind, proceed })
    else proceed()
  }
  function resolve(confirmed: boolean) {
    setPrompt(undefined)
    if (confirmed) {
      if (pending?.kind === 'selection') clear()
      pending?.proceed()
    } else if (blocker.state === 'blocked') blocker.reset()
  }

  return { request, resolve, pending: pending?.kind }
}
