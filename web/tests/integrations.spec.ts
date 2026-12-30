import { expect, test } from '@playwright/test'
import { createServer, type ViteDevServer } from 'vite'

let server: ViteDevServer
let base: string

test.beforeAll(async () => {
  server = await createServer({ server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
  await server.listen()
  base = server.resolvedUrls!.local[0]!
})
test.afterAll(() => server.close())

test('refreshing the signup terms requires fresh consent', async ({ page }) => {
  await page.clock.install()
  let revision = 1
  await page.route('**/api/v2/public/integrations', route => route.fulfill({ json: {
    providers: [], methods: [], email_registration: true, registration_terms: 'Terms ' + revision,
    terms_revision: String(revision),
  } }))
  await page.goto(base + 'register?lang=en')
  const consent = page.getByRole('checkbox', { name: 'I agree to these terms' })
  await consent.check()
  revision++
  await page.clock.fastForward(61_000)
  await page.evaluate(() => window.dispatchEvent(new Event('visibilitychange')))
  await expect(page.getByText('Terms 2')).toBeVisible()
  await expect(consent).not.toBeChecked()
  await expect(consent).toHaveJSProperty('required', true)
})

test('login, upstream checks and checkout use server state', async ({ page }) => {
  const total = { currency: 'CNY', minor_units: '72000', scale: 2 }
  let paid = false
  const health = { status: 'unknown', expires_at: new Date(Date.now() + 3600000).toISOString() }
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    if (url.origin !== new URL(base).origin) return route.abort()
    if (!url.pathname.startsWith('/api/')) return route.continue()
    const path = url.pathname.split('/api/v2/')[1]
    const json = (data: unknown) => route.fulfill({ json: data })
    switch (path) {
      case 'public/integrations':
        return json({ enabled: true, providers: [{ name: 'GitHub' }, { name: 'OpenAI', platform: 'openai' }],
          methods: [{ method: 'alipay', total, title: 'Plus', product_id: 'plus', product_revision: '2',
            credit: { currency: 'USD', scale: 2, minor_units: '11000' }, bonus_minor: '1000', fee_bps: 0, timeout_minutes: 30 }] })
      case 'oauth/GitHub/start':
        expect(request.postDataJSON()).toEqual({ purpose: 'login' })
        return json({ url: base + 'auth/callback' })
      case 'me':
        return json({ display_name: 'Operator', actions: ['publish'] })
      case 'me/identities':
        return json(['GitHub'])
      case 'admin/accounts':
        return json({ items: [{ id: '1', name: '运营账号'.repeat(20), enabled: true, platform: 'openai', access_mode: 'oauth', configured: true }] })
      case 'admin/accounts/1/authorization':
        return json({ health,
          pauses: [{ model: 'example', reason: 'limited', retry_at: new Date().toISOString() }] })
      case 'admin/accounts/1/health':
        health.status = 'healthy'
        return json(health)
      case 'admin/groups':
        return json({ items: [] })
      case 'admin/accounts/1/monitor':
        return json({ revision: '1', candidate_revision: '1', samples: [], proxies: [] })
      case 'orders':
        expect(request.postDataJSON()).toEqual({ method: 'alipay', product_id: 'plus', product_revision: '2' })
        expect(request.headers()['idempotency-key']).toBeTruthy()
        return json({ id: '8' })
      case 'orders/8/confirm':
        paid = true
        return json({})
      case 'orders/8':
        return json({ total, status: paid ? 'paid' : 'pending', next_action: paid ? null : { kind: 'qr_code', value: base } })
      default: return route.abort()
    }
  })
  await page.goto(base + 'login')
  await page.getByRole('button', { name: /GitHub/ }).click()
  await expect(page.getByRole('heading', { name: 'Operator' })).toBeVisible()
  await expect(page.getByText(/已绑定 GitHub|Linked to GitHub/)).toBeVisible()
  await page.setViewportSize({ width: 320, height: 740 })
  await page.goto(base + 'admin/accounts')
  await page.getByRole('button', { name: /检查连接|Check connection/ }).click()
  await expect(page.getByText(/healthy/)).toBeVisible()
  await page.reload()
  await expect(page.getByText(/example · limited/)).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  await page.setViewportSize({ width: 1280, height: 800 })
  await page.goto(base + 'purchase')
  await page.getByRole('button', { name: /alipay/ }).click()
  await expect(page.locator('section svg')).toBeVisible()
  await page.getByRole('button', { name: /核实付款|Check payment/ }).click()
  await expect(page.getByText(/paid/)).toBeVisible()
  await expect(page.locator('section svg')).toHaveCount(0)
  expect(await page.pageErrors()).toEqual([])
})

test('audit confirmation follows the displayed revision and paginates by cursor', async ({ page }) => {
  const now = new Date().toISOString()
  await page.setViewportSize({ width: 320, height: 740 })
  const event = { id: '3', actor: '1', subject: '2', action: 'confirm_compliance', created_at: now }
  let revision = 1
  let confirmed = false
  await page.route('**/api/v2/**', async route => {
    const request = route.request()
    const url = new URL(request.url())
    switch (url.pathname) {
      case '/api/v2/me':
        return route.fulfill({ json: { display_name: 'Operator', actions: ['audit'] } })
      case '/api/v2/me/identities':
        return route.fulfill({ json: [] })
      case '/api/v2/public/integrations':
        return route.fulfill({ json: { providers: [], methods: [] } })
      case '/api/v2/admin/compliance':
        if (request.method() === 'GET') return route.fulfill({ json: {
          notice: 'Policy ' + revision + '\n' + '合规说明'.repeat(32), revision: String(revision), confirmed_at: confirmed ? now : null,
        } })
        expect(request.postDataJSON()).toEqual({ revision: String(revision) })
        if (revision === 1) {
          revision++
          return route.fulfill({ status: 412, json: { error: { code: 'revision_mismatch' } } })
        }
        confirmed = true
        return route.fulfill({ status: 204 })
      case '/api/v2/admin/audit':
        if (!confirmed) return route.fulfill({ json: { items: [], as_of: now } })
        if (url.searchParams.get('before') === event.id) {
          return route.fulfill({ json: { items: [{ ...event, id: '2', action: 'external_bind' }], as_of: now } })
        }
        return route.fulfill({ json: { items: [event], next_cursor: event.id, as_of: now } })
      case '/api/v2/admin/ingress':
        return route.fulfill({ json: { ready: true, unauthorized: 11, forbidden: 3, throttled: 5, other: 0 } })
      default: return route.abort()
    }
  })
  await page.goto(base + 'auth/callback?lang=en')
  await page.getByRole('link', { name: 'Compliance and audit' }).click()
  const accept = page.getByRole('button', { name: 'I have read and confirm' })
  await expect(page.getByText('Policy 1')).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  await accept.click()
  await expect(page.getByText('Policy 2')).toBeVisible()
  await expect(page.getByRole('alert')).toContainText('notice changed')
  await accept.click()
  await expect(page.getByText(/Confirmed on/)).toBeVisible()
  await expect(page.getByText('confirm_compliance')).toBeVisible()
  await page.getByRole('button', { name: 'Load older entries' }).click()
  await expect(page.getByText('external_bind')).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  await page.getByRole('link', { name: 'Instance ingress' }).click()
  await expect(page.getByText('Dependencies ready')).toBeVisible()
  await expect(page.getByText('11', { exact: true })).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  expect(await page.pageErrors()).toEqual([])
})
