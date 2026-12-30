import type { ComponentType } from 'react'
import type { Action } from '../api/http'
import { loadSetupAuth, loadSignIn, loadPublicAuth, loadUserAuth } from '../features/auth'
import { loadPublicJobs, loadUserJobs } from '../features/jobs'
import { loadPublicUsage, loadUserUsage } from '../features/usage'
import { RouteError } from './boundaries'
import { i18n, ready } from './i18n'
import { parseSearch, type Layout, type Navigation, type PageId, type RouteSpec } from './navigation'

function pages<Page extends string>(
  layout: Layout,
  namespace: string,
  load: () => Promise<Record<Page, ComponentType>>,
) {
  const workspace = layout === 'user' || layout === 'admin'
  return (id: PageId, path: string, page: Page, actions: Action[] = [], nav: Navigation = {}): RouteSpec => ({
    id,
    path,
    handle: { layout, actions, parseSearch, titleKey: `${workspace ? 'workspace' : 'app'}:pages.${id}`, ...nav },
    lazy: async () => {
      const [components] = await Promise.all([
        load(),
        ready.then(() => i18n.loadNamespaces(workspace ? ['workspace', namespace] : namespace)),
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

export const setupPages = [
  setupAuth('setup', '/setup', 'Setup', ['install']),
]

export const publicPages = [
  publicAuth('site', '/home', 'SiteHome', [], { group: 'public' }),
  publicAuth('models', '/models', 'Catalog', [], { group: 'public' }),
  publicJobs('batchGuide', '/batch-image', 'BatchGuide', [], { group: 'public' }),
  publicUsage('keyUsage', '/key-usage', 'SelfCheck', ['self_check'], { group: 'public' }),
  signIn('login', '/login', 'SignIn'),
  publicAuth('register', '/register', 'Registration', [], { visibility: 'registration' }),
  publicAuth('recover', '/recovery', 'Recovery', [], { parent: 'login' }),
  publicAuth('callback', '/auth/callback', 'ExternalReturn', [], { parent: 'login' }),
  publicAuth('oauthReturn', '/auth/oauth/callback', 'ExternalReturn', [], { parent: 'login' }),
  publicAuth('binding', '/auth/bind', 'BindDecision', [], { parent: 'login', placeholder: true }),
  publicAuth('legal', '/legal/:id', 'PublicPage', [], { placeholder: true }),
  publicAuth('content', '/pages/:id', 'PublicPage', [], { placeholder: true }),
  publicJobs('batchDocs', '/docs/batch-image', 'BatchGuide', [], { parent: 'batchGuide' }),
]

export const userPages = [
  userUsage('workspace', '/dashboard', 'UsageOverview', ['read'], { group: 'work' }),
  keys('keys', '/keys', 'KeyList', ['list'], { group: 'work' }),
  userUsage('chat', '/chat', 'ChatWorkspace', ['consume'], { group: 'work' }),
  userJobs('jobs', '/jobs', 'JobList', ['list'], { group: 'work' }),
  userUsage('usage', '/usage', 'UsageOverview', ['list'], { group: 'work' }),
  subscriptions('wallet', '/wallet', 'Wallet', ['read'], { group: 'expenses' }),
  subscriptions('subscriptions', '/subscriptions', 'SubscriptionList', ['list'], { group: 'expenses' }),
  orders('products', '/purchase', 'Products', ['read'], { group: 'expenses' }),
  subscriptions('redeem', '/redeem', 'Redemption', ['create'], { group: 'expenses' }),
  subscriptions('referrals', '/referrals', 'Referrals', ['read'], { group: 'expenses', placeholder: true }),
  userAuth('profile', '/profile', 'Profile', ['read'], { group: 'personal' }),
  userAuth('security', '/security', 'Security', ['read'], { group: 'personal' }),
  userAuth('delegations', '/mcp', 'Delegations', ['delegate'], { group: 'personal' }),
  userAuth('authorizeMcp', '/mcp/authorize', 'Authorize', [], { parent: 'delegations' }),
  keys('key', '/keys/:id', 'KeyEditor', ['read'], { parent: 'keys' }),
  userUsage('call', '/calls/:id', 'CallDetails', ['read'], { parent: 'usage' }),
  orders('orders', '/orders', 'OrderList', ['list'], { parent: 'products', placeholder: true }),
  orders('order', '/orders/:id', 'OrderDetails', ['read'], { parent: 'products' }),
  orders('requestRefund', '/orders/:id/refund', 'RefundApplication', ['request_refund'], { parent: 'order', placeholder: true }),
  userJobs('newJob', '/jobs/new', 'JobCreate', ['consume'], { parent: 'jobs' }),
  userJobs('job', '/jobs/:id', 'JobDetail', ['read'], { parent: 'jobs' }),
]

export const checkoutPages = [
  checkout('checkout', '/checkout/:id', 'Checkout', ['read']),
  checkout('paymentReturn', '/checkout/return', 'CheckoutReturn', ['read'], { parent: 'checkout' }),
  checkout('wechatReturn', '/payment/wechat/callback', 'CheckoutReturn', ['read'], { parent: 'checkout' }),
]

export const adminPages = [
  ops('operations', '/admin/ops', 'Operations', ['diagnose'], { group: 'runtime' }),
  ops('adminUsage', '/admin/usage', 'UsageExplorer', ['list'], { group: 'runtime' }),
  ops('channelHealth', '/admin/monitor', 'ChannelHealth', ['diagnose'], { group: 'runtime' }),
  ops('alerts', '/admin/alerts', 'AlertInbox', ['diagnose'], { group: 'runtime' }),
  ops('audit', '/admin/audit', 'AuditLog', ['audit'], { group: 'runtime' }),
  accounts('accounts', '/admin/accounts', 'AccountList', ['list'], { group: 'access' }),
  accounts('proxies', '/admin/proxies', 'ProxyList', ['list'], { group: 'access' }),
  routing('groups', '/admin/groups', 'GroupList', ['list'], { group: 'access' }),
  routing('channels', '/admin/channels', 'ChannelList', ['list'], { group: 'access' }),
  pricing('pricing', '/admin/pricing', 'Pricing', ['set_price'], { group: 'access' }),
  billing('adminUsers', '/admin/users', 'UserManagement', ['list'], { group: 'business' }),
  billing('adminSubscriptions', '/admin/subscriptions', 'SubscriptionManagement', ['list'], { group: 'business' }),
  billing('adminOrders', '/admin/orders', 'OrderManagement', ['list'], { group: 'business', visibility: 'read_orders', placeholder: true }),
  billing('reviews', '/admin/reviews', 'ReviewQueue', ['read'], { group: 'business', visibility: 'read_reviews' }),
  billing('billing', '/admin/billing', 'BillingOverview', ['read'], { group: 'business', visibility: 'reconcile' }),
  billing('vouchers', '/admin/vouchers', 'Vouchers', ['list'], { group: 'business' }),
  settings('settings', '/admin/settings/:section', 'Settings', ['read'], { group: 'config', visibility: 'read_settings' }),
  billing('refund', '/admin/refunds/:id', 'RefundApproval', ['approve_refund'], { parent: 'adminOrders', placeholder: true }),
  ops('adminCall', '/admin/calls/:id', 'CallTimeline', ['diagnose'], { parent: 'adminUsage', visibility: 'read_reviews' }),
]

const allPages = [...setupPages, ...publicPages, ...userPages, ...checkoutPages, ...adminPages]
export const pageById = new Map<string, RouteSpec>(allPages.map(page => [page.id, page]))

export function page(id: PageId): RouteSpec {
  const spec = pageById.get(id)
  if (!spec) throw new Error(`Unknown page: ${id}`)
  return spec
}
