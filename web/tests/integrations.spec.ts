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

test('login, upstream checks and checkout use server state', async ({ page }) => {
  const total = { currency: 'CNY', minor_units: '72000', scale: 2 }
  let paid = false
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
          methods: [{ method: 'alipay', total }] })
      case 'oauth/GitHub/start':
        expect(request.postDataJSON()).toEqual({ purpose: 'login' })
        return json({ url: base + 'auth/callback' })
      case 'me':
        return json({ display_name: 'Operator', actions: ['publish'] })
      case 'admin/accounts':
        return json({ items: [{ id: '1', name: 'Agent', enabled: true, platform: 'openai', access_mode: 'oauth', configured: true }] })
      case 'admin/accounts/1/health':
        return json({ status: 'healthy', expires_at: new Date().toISOString() })
      case 'orders':
        expect(request.postDataJSON().method).toBe('alipay')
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
  await page.goto(base + 'admin/accounts')
  await page.getByRole('button', { name: /检查连接|Check connection/ }).click()
  await expect(page.getByText(/healthy/)).toBeVisible()
  await page.goto(base + 'purchase')
  await page.getByRole('button', { name: /alipay/ }).click()
  await expect(page.locator('section svg')).toBeVisible()
  await page.getByRole('button', { name: /核实付款|Check payment/ }).click()
  await expect(page.getByText(/paid/)).toBeVisible()
  await expect(page.locator('section svg')).toHaveCount(0)
  expect(await page.pageErrors()).toEqual([])
})
