import { QueryClientProvider } from '@tanstack/react-query'
import { I18nextProvider } from 'react-i18next'
import { RouterProvider } from 'react-router'
import { queryClient } from '../api/query-client'
import { AssetRecovery } from './boundaries'
import { i18n } from './i18n'
import { router } from './routes'

export function App() {
  return (
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={queryClient}>
        <AssetRecovery />
        <RouterProvider router={router} />
      </QueryClientProvider>
    </I18nextProvider>
  )
}
