import type { ComponentType } from 'react'
import { createBrowserRouter, replace } from 'react-router'
import type { Action } from '../api/http'
import { loadSetupAuth, loadSignIn, loadPublicAuth, loadUserAuth } from '../features/auth'
import { loadPublicJobs, loadUserJobs } from '../features/jobs'
import { loadPublicUsage, loadUserUsage } from '../features/usage'
import { NotFound, RouteError, RouteLoading } from './boundaries'
import { i18n, ready } from './i18n'
import { RootLayout } from './layouts'
import { parseSearch, type Layout, type RouteSpec } from './navigation'

function pages<Page extends string>(
  layout: Layout,
  namespace: string,
  load: () => Promise<Record<Page, ComponentType>>,
) {
  return (id: string, path: string, page: Page, ...actions: Action[]): RouteSpec => ({
    id,
    path,
    handle: { layout, actions, parseSearch },
    lazy: async () => {
      const [components] = await Promise.all([
        load(),
        ready.then(() => i18n.loadNamespaces(namespace)),
      ])
      return { Component: components[page] }
    },
    ErrorBoundary: RouteError,
  })
}

const setupAuth = pages('setup', 'auth', loadSetupAuth)
const signIn = pages('public', 'auth', loadSignIn)
const publicAuth = pages('public', 'auth', loadPublicAuth)
const publicUsage = pages('public', 'usage', loadPublicUsage)
const publicJobs = pages('public', 'jobs', loadPublicJobs)
const userUsage = pages('user', 'usage', loadUserUsage)
const userAuth = pages('user', 'auth', loadUserAuth)
const keys = pages('user', 'keys', () => import('../features/keys'))
const subscriptions = pages('user', 'subscriptions', () => import('../features/subscriptions'))
const orders = pages('user', 'orders', () => import('../features/orders'))
const userJobs = pages('user', 'jobs', loadUserJobs)
const checkout = pages('checkout', 'checkout', () => import('../features/checkout'))
const ops = pages('admin', 'ops', () => import('../features/ops'))
const accounts = pages('admin', 'accounts', () => import('../features/accounts'))
const routing = pages('admin', 'routing', () => import('../features/routing'))
const pricing = pages('admin', 'pricing', () => import('../features/pricing'))
const billing = pages('admin', 'billing', () => import('../features/billing'))
const settings = pages('admin', 'settings', () => import('../features/settings'))

export const setupRoutes = [
  setupAuth('setup', '/setup', 'Setup', 'install'),
]

export const publicRoutes = [
  { id: 'home', path: '/', loader: () => replace('/login') },
  publicAuth('site', '/home', 'SiteHome'),
  signIn('login', '/login', 'SignIn'),
  publicAuth('register', '/register', 'Registration'),
  publicAuth('recover', '/recovery', 'Recovery'),
  publicAuth('callback', '/auth/callback', 'ExternalReturn'),
  publicAuth('oauthReturn', '/auth/oauth/callback', 'ExternalReturn'),
  publicAuth('binding', '/auth/bind', 'BindDecision'),
  publicAuth('models', '/models', 'Catalog'),
  publicAuth('legal', '/legal/:id', 'PublicPage'),
  publicAuth('content', '/pages/:id', 'PublicPage'),
  publicUsage('keyUsage', '/key-usage', 'SelfCheck', 'self_check'),
  publicJobs('batchGuide', '/batch-image', 'BatchGuide'),
  publicJobs('batchDocs', '/docs/batch-image', 'BatchGuide'),
]

export const userRoutes = [
  userUsage('workspace', '/dashboard', 'UsageOverview', 'read'),
  userAuth('profile', '/profile', 'Profile', 'read'),
  userAuth('security', '/security', 'Security', 'read'),
  userAuth('delegations', '/mcp', 'Delegations', 'delegate'),
  userAuth('authorizeMcp', '/mcp/authorize', 'Authorize'),
  keys('keys', '/keys', 'KeyList', 'list'),
  keys('key', '/keys/:id', 'KeyEditor', 'read'),
  userUsage('usage', '/usage', 'UsageOverview', 'list'),
  userUsage('call', '/calls/:id', 'CallDetails', 'read'),
  userUsage('chat', '/chat', 'ChatWorkspace', 'consume'),
  subscriptions('subscriptions', '/subscriptions', 'SubscriptionList', 'list'),
  subscriptions('wallet', '/wallet', 'Wallet', 'read'),
  subscriptions('redeem', '/redeem', 'Redemption', 'create'),
  subscriptions('referrals', '/referrals', 'Referrals', 'read'),
  orders('products', '/purchase', 'Products', 'read'),
  orders('orders', '/orders', 'OrderList', 'list'),
  orders('order', '/orders/:id', 'OrderDetails', 'read'),
  orders('requestRefund', '/orders/:id/refund', 'RefundApplication', 'request_refund'),
  userJobs('jobs', '/jobs', 'JobList', 'list'),
  userJobs('newJob', '/jobs/new', 'JobCreate', 'consume'),
  userJobs('job', '/jobs/:id', 'JobDetail', 'read'),
]

export const checkoutRoutes = [
  checkout('checkout', '/checkout/:id', 'Checkout', 'read'),
  checkout('paymentReturn', '/checkout/return', 'CheckoutReturn', 'read'),
  checkout('wechatReturn', '/payment/wechat/callback', 'CheckoutReturn', 'read'),
]

export const adminRoutes = [
  { id: 'admin', path: '/admin', loader: () => replace('/admin/ops') },
  accounts('accounts', '/admin/accounts', 'AccountList', 'list'),
  accounts('proxies', '/admin/proxies', 'ProxyList', 'list'),
  routing('groups', '/admin/groups', 'GroupList', 'list'),
  routing('channels', '/admin/channels', 'ChannelList', 'list'),
  pricing('pricing', '/admin/pricing', 'Pricing', 'set_price'),
  billing('billing', '/admin/billing', 'BillingOverview', 'read'),
  billing('adminOrders', '/admin/orders', 'OrderManagement', 'list'),
  billing('reviews', '/admin/reviews', 'ReviewQueue', 'read'),
  billing('adminSubscriptions', '/admin/subscriptions', 'SubscriptionManagement', 'list'),
  billing('vouchers', '/admin/vouchers', 'Vouchers', 'list'),
  billing('adminUsers', '/admin/users', 'UserManagement', 'list'),
  billing('refund', '/admin/refunds/:id', 'RefundApproval', 'approve_refund'),
  ops('operations', '/admin/ops', 'Operations', 'diagnose'),
  ops('adminCall', '/admin/calls/:id', 'CallTimeline', 'diagnose'),
  ops('adminUsage', '/admin/usage', 'UsageExplorer', 'list'),
  ops('channelHealth', '/admin/monitor', 'ChannelHealth', 'diagnose'),
  ops('alerts', '/admin/alerts', 'AlertInbox', 'diagnose'),
  ops('audit', '/admin/audit', 'AuditLog', 'audit'),
  settings('settings', '/admin/settings/:section', 'Settings', 'read'),
]

export const router = createBrowserRouter([
  {
    Component: RootLayout,
    HydrateFallback: RouteLoading,
    ErrorBoundary: RouteError,
    children: [
      { lazy: () => import('./SetupLayout'), children: setupRoutes },
      { lazy: () => import('./PublicLayout'), children: publicRoutes },
      { lazy: () => import('./UserLayout'), children: userRoutes },
      { lazy: () => import('./CheckoutLayout'), children: checkoutRoutes },
      { lazy: () => import('./AdminLayout'), children: adminRoutes },
      { path: '*', Component: NotFound },
    ],
  },
])
