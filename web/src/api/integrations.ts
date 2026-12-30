import { useMutation, useQuery } from '@tanstack/react-query'
import { api, type Params } from './http'

export function useIntegrations() {
  return useQuery({
    queryKey: ['public', 'integrationOptions'],
    queryFn: ({ signal }) => api('integrationOptions', {}, signal),
    staleTime: 60_000,
  })
}

export function useAuthorization() {
  return useMutation({
    mutationFn: (params: Params<'startAuthorization'>) => api('startAuthorization', params),
    onSuccess: ({ url }) => location.assign(url),
  })
}
