import { createBrowserRouter, replace } from 'react-router'
import { NotFound, RootError, RouteLoading } from './boundaries'
import { RootLayout } from './layouts'
import { adminPages, checkoutPages, publicPages, setupPages, userPages } from './route-table'

export const setupRoutes = setupPages
export const publicRoutes = [
  { id: 'home', path: '/', Component: RouteLoading, loader: () => replace('/login') },
  ...publicPages,
]
export const userRoutes = userPages
export const checkoutRoutes = checkoutPages
// The admin layout resolves the first readable destination before rendering.
export const adminRoutes = [{ id: 'admin', path: '/admin', Component: RouteLoading }, ...adminPages]

const recheckSession = () => true

export const router = createBrowserRouter([
  {
    Component: RootLayout,
    HydrateFallback: RouteLoading,
    ErrorBoundary: RootError,
    children: [
      { lazy: () => import('./SetupLayout'), children: setupRoutes },
      { lazy: () => import('./PublicLayout'), children: publicRoutes },
      { lazy: () => import('./UserLayout'), shouldRevalidate: recheckSession, children: userRoutes },
      { lazy: () => import('./CheckoutLayout'), shouldRevalidate: recheckSession, children: checkoutRoutes },
      { lazy: () => import('./AdminLayout'), shouldRevalidate: recheckSession, children: adminRoutes },
      { path: '*', Component: NotFound },
    ],
  },
])
