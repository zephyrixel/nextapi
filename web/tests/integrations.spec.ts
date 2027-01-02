import { expect, test } from '@playwright/test'
import { createServer, type ViteDevServer } from 'vite'
import { account, operator, paidOrder, pendingOrder } from './fixtures'

let server: ViteDevServer
let base: string

test.beforeAll(async () => {
  server = await createServer({ server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
  await server.listen()
  base = server.resolvedUrls!.local[0]!
})
test.afterAll(() => server.close())

test.beforeEach(async ({ page }) => {
  await page.route('**/api/v2/**', route => route.abort())
  await page.route('**/api/v2/me', route => route.fulfill({ json: operator }))
  await page.route('**/api/v2/public/site', route => route.fulfill({ json: { registration_open: true } }))
  await page.route('**/api/v2/public/content', route => route.fulfill({
    json: { admin_only: false, documents: [], prices: [] },
  }))
})

test('the connection table exports only public client endpoints', async ({ page }) => {
  await page.goto(base + 'keys?lang=en')
  const link = page.locator('a[download="endpoints.csv"]')
  const pending = page.waitForEvent('download')
  await link.click()
  const download = await pending
  let csv = ''
  for await (const chunk of await download.createReadStream()) csv += chunk
  const origin = new URL(base).origin
  expect(csv).toBe([
    'client,base_url', 'OpenAI,' + origin + '/v1', 'Codex,' + origin + '/backend-api/codex',
  ].join('\r\n'))
})

test('the batch guide alias handles missing sections and links back to the guide', async ({ page }) => {
  await page.goto(base + 'docs/batch-image?lang=en&section=missing')
  await expect(page.getByRole('heading', { name: "Section unavailable" })).toBeVisible()
  await page.getByRole('article').getByRole('link', { name: 'Batch image guide' }).click()
  await expect(page).toHaveURL(base + 'batch-image')
  await expect(page.getByRole('heading', { name: 'Batch image guide' })).toBeVisible()
  await expect(page.locator('article ol > li')).toHaveCount(3)
})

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

test('login and upstream checks use server state', async ({ page }) => {
  const upstream = account('1', '运营账号'.repeat(20))
  const health = { status: 'unknown', expires_at: new Date(Date.now() + 3600000).toISOString() }
  await page.route('**/api/v2/**', route => {
    const request = route.request()
    const path = new URL(request.url()).pathname.slice('/api/v2/'.length)
    const json = (data: unknown) => route.fulfill({ json: data })
    switch (path) {
      case 'public/integrations':
        return json({ enabled: true, providers: [{ name: 'GitHub' }, { name: 'OpenAI', platform: 'openai' }],
          methods: [] })
      case 'oauth/GitHub/start':
        expect(request.postDataJSON()).toEqual({ purpose: 'login' })
        return json({ url: base + 'auth/callback' })
      case 'me/identities':
        return json(['GitHub'])
      case 'admin/accounts':
        return json({ items: [upstream] })
      case 'admin/accounts/1':
        return json(upstream)
      case 'admin/accounts/1/authorization':
        return json({ health,
          pauses: [{ model: 'example', reason: 'limited', retry_at: new Date().toISOString() }] })
      case 'admin/accounts/1/health':
        health.status = 'healthy'
        return json(health)
      case 'admin/groups':
        return json({ items: [] })
      default: return route.fallback()
    }
  })
  await page.goto(base + 'login')
  await page.getByRole('button', { name: /GitHub/ }).click()
  await expect(page.getByRole('heading', { name: 'Operator' })).toBeVisible()
  await expect(page.getByText(/已绑定 GitHub|Linked to GitHub/)).toBeVisible()
  await page.setViewportSize({ width: 320, height: 740 })
  async function openAuthorization() {
    await page.getByRole('button', { name: upstream.name }).click()
    await page.getByRole('button', { name: 'Authorization', exact: true }).click()
  }
  await page.goto(base + 'admin/accounts?lang=en')
  await openAuthorization()
  await page.getByRole('button', { name: /检查连接|Check connection/ }).click()
  await expect(page.getByText(/healthy/)).toBeVisible()
  await page.reload()
  await openAuthorization()
  await expect(page.getByText(/example · limited/)).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320)
  expect(await page.pageErrors()).toEqual([])
})

test('only a confirmed quote creates an order, including across a payment return', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('nextapi.language', 'en'))
  const total = { currency: 'CNY', minor_units: '72000', scale: 2 }
  let order = pendingOrder('8', total)
  order.next_action = { kind: 'qr_code', value: base }
  let placed = 0
  await page.route('**/api/v2/**', route => {
    const request = route.request()
    const json = (data: unknown) => route.fulfill({ json: data })
    switch (new URL(request.url()).pathname.slice('/api/v2/'.length)) {
      case 'public/integrations':
        return json({ enabled: true, providers: [],
          methods: [{ method: 'alipay', total, title: 'Plus', product_id: 'plus', product_revision: '2',
            credit: { currency: 'USD', scale: 2, minor_units: '11000' }, bonus_minor: '1000', fee_bps: 0, timeout_minutes: 30 }] })
      case 'orders':
        expect(request.postDataJSON()).toEqual({ method: 'alipay', product_id: 'plus', product_revision: '2' })
        expect(request.headers()['idempotency-key']).toBeTruthy()
        placed++
        return route.fulfill({ status: 201, json: order })
      case 'orders/8/confirm':
        order = paidOrder(order)
        return json(order)
      case 'orders/8':
        return json(order)
      default: return route.fallback()
    }
  })
  await page.goto(base + 'purchase')
  const confirm = page.getByRole('button', { name: 'Confirm and place order' })
  await expect(confirm).toBeDisabled()
  await page.getByRole('radio', { name: /Alipay/ }).check()
  await expect(page.locator('aside dd').filter({ hasText: '720.00' })).toBeVisible()
  expect(placed).toBe(0)
  await confirm.click()
  const qr = page.locator('figure svg')
  await expect(qr).toBeVisible()
  await page.setViewportSize({ width: 320, height: 640 })
  await expect(page.getByText(/another device/)).toBeVisible()
  await expect(page.getByRole('button', { name: 'Check payment' })).toBeInViewport({ ratio: 1 })
  const cancel = page.getByRole('button', { name: 'Cancel order', exact: true })
  await cancel.click()
  await expect(page.getByRole('button', { name: 'Keep order' })).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(cancel).toBeFocused()
  await page.getByRole('button', { name: 'Check payment' }).click()
  await expect(page.getByText('Paid', { exact: true })).toBeVisible()
  await expect(page.getByText('Granted', { exact: true })).toBeVisible()
  await expect(qr).toHaveCount(0)
  await page.goto(base + 'checkout/return?order_id=8')
  await expect(page).toHaveURL(base + 'checkout/8')
  await page.reload()
  await expect(page.getByText('Paid', { exact: true })).toBeVisible()
  expect(placed).toBe(1)
  expect(await page.pageErrors()).toEqual([])
})

test('audit confirmation follows the displayed revision and paginates by cursor', async ({ page }) => {
  const now = new Date().toISOString()
  await page.setViewportSize({ width: 320, height: 740 })
  const event = { id: '3', actor: '1', subject: '2', action: 'confirm_compliance', created_at: now }
  let revision = 1
  let confirmed = false
  await page.route('**/api/v2/**', route => {
    const request = route.request()
    const url = new URL(request.url())
    switch (url.pathname) {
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
      case '/api/v2/admin/audit/retention':
        return route.fulfill({ json: { revision: '1', retention_days: null } })
      case '/api/v2/admin/audit':
        if (!confirmed) return route.fulfill({ json: { items: [], as_of: now } })
        if (url.searchParams.get('before') === event.id) {
          return route.fulfill({ json: { items: [{ ...event, id: '2', action: 'external_bind' }], as_of: now } })
        }
        return route.fulfill({ json: { items: [event], next_cursor: event.id, as_of: now } })
      case '/api/v2/admin/ingress':
        return route.fulfill({ json: { ready: true, unauthorized: 11, forbidden: 3, throttled: 5, other: 0 } })
      default: return route.fallback()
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

test('delegated settings only read the granted section', async ({ page }) => {
  const reads: string[] = []
  await page.route('**/api/v2/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v2/me') return route.fulfill({ json: {
      ...operator, actions: ['list'], delegated_actions: ['read_settings'], setting_sections: ['billing'],
    } })
    if (path.startsWith('/api/v2/admin/')) reads.push(path)
    if (path === '/api/v2/admin/settings/billing') return route.fulfill({ json: {
      section: 'billing', fields: [{ name: 'orders_open', kind: 'value', value: true }],
    } })
    return route.abort()
  })
  await page.goto(base + 'admin?lang=en')
  await expect(page).toHaveURL(base + 'admin/settings/billing')
  await expect(page.getByText('On', { exact: true })).toBeVisible()
  await expect(page.getByRole('switch')).toHaveCount(0)
  await page.goto(base + 'admin/settings/site?lang=en')
  await expect(page.getByRole('heading', { name: /don’t have access/ })).toBeVisible()
  expect([...new Set(reads)]).toEqual(['/api/v2/admin/settings/billing'])
})

test('a background read renews the session once and drops selection on authority changes', async ({ page }) => {
  let status = 200
  let renewals = 0
  const denied = () => ({ status, json: { error: { code: status === 401 ? 'unauthenticated' : 'forbidden' } } })
  await page.route('**/api/v2/me', route => route.fulfill(status === 401 ? denied() : {
    json: status === 403 ? { ...operator, actions: ['list'], authority_revision: '2' } : operator,
  }))
  await page.route('**/api/v2/sessions/refresh', route => {
    renewals++
    status = 200
    return route.fulfill({ json: { step: 'authenticated' } })
  })
  await page.route('**/api/v2/admin/accounts?*', route => route.fulfill(status === 200
    ? { json: { items: [account('1', 'Studio')] } } : denied()))
  await page.goto(base + 'admin/accounts?lang=en')
  const selection = page.getByRole('row').filter({ hasText: 'Studio' }).getByRole('checkbox')
  await selection.check()
  const resume = () => page.evaluate(() => window.dispatchEvent(new Event('visibilitychange')))
  status = 401
  await resume()
  await expect(selection).not.toBeChecked()
  await expect(selection).toBeVisible()
  status = 403
  await resume()
  await expect(page.getByRole('heading', { name: /don’t have access/ })).toBeVisible()
  await expect(page.getByText('Studio')).toHaveCount(0)
  expect(renewals).toBe(1)
})

test('account filters and selection are mutually exclusive across repeated toggles', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 })
  const items = [account('2', 'Alpha'), account('14', 'Studio')]
  await page.route('**/api/v2/admin/accounts?*', route => route.fulfill({ json: { items } }))
  await page.goto(base + 'admin/accounts?lang=en')
  const search = page.getByRole('searchbox', { name: 'Filter accounts' })
  const sort = page.getByRole('columnheader', { name: 'Account' }).getByRole('button')
  await sort.click()
  await sort.click()
  const row = page.getByRole('checkbox', { name: 'Select account Studio #14' })
  await expect(page.locator('tbody tr').first()).toContainText('Studio')
  for (let n = 0; n < 2; n++) {
    await row.check()
    await expect(search).toHaveCount(0)
    await row.uncheck()
    await expect(search).toHaveCount(1)
  }
  await row.check()
  const change = page.getByRole('button', { name: 'Change filters' })
  await change.click()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await expect(row).toBeChecked()
  await change.click()
  await page.getByRole('dialog').getByRole('button', { name: 'Clear selection' }).click()
  await expect(search).toBeFocused()
  await search.fill('Alpha')
  await search.press('Enter')
  await expect(row).toHaveCount(0)
  await expect(page.getByRole('checkbox', { checked: true })).toHaveCount(0)
  await expect(change).toHaveCount(0)
})

test('account drafts survive inspector reflow and tab changes until explicitly discarded', async ({ page }) => {
  const items = [account('1', 'Studio'), account('2', 'Alpha')]
  const path = '**/api/v2/admin/accounts'
  const patches: unknown[] = []
  await page.route(path + '?*', route => route.fulfill({ json: { items } }))
  for (const item of items) {
    item.group_ids = ['3']
    await page.route(path + '/' + item.id, route => {
      if (route.request().method() === 'PATCH') {
        patches.push(route.request().postDataJSON())
        Object.assign(item, { name: 'Revised', revision: '2' })
      }
      return route.fulfill({ json: item, headers: { etag: JSON.stringify(item.revision) } })
    })
  }
  await page.route('**/api/v2/admin/groups?*', route => route.fulfill({
    json: { items: [{ id: '3', platform: 'openai', name: 'Main' }] },
  }))
  const resize = (width: number) => page.setViewportSize({ width, height: 900 })
  const button = (name: string) => page.getByRole('button', { name, exact: true })
  await resize(1440)
  await page.goto(base + 'admin/accounts?lang=en')
  await button('Studio').click()
  const name = page.getByRole('textbox', { name: 'Account', exact: true })
  await name.fill('Revised')
  await resize(1399)
  await expect(page.getByRole('dialog')).toBeVisible()
  await expect(name).toHaveValue('Revised')
  await page.keyboard.press('Escape')
  await button('Keep editing').click()
  await expect(name).toHaveValue('Revised')
  await button('Concurrency limit').click()
  const limit = page.getByRole('spinbutton', { name: 'Concurrency limit' })
  await limit.fill('7')
  await resize(1440)
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(limit).toHaveValue('7')
  await button('General').click()
  await expect(name).toHaveValue('Revised')
  await button('Alpha').click()
  await button('Keep editing').click()
  await expect(name).toHaveValue('Revised')
  await button('Save changes').click()
  await page.getByRole('dialog').getByRole('button', { name: 'Save changes' }).click()
  await expect(button('Revised')).toBeVisible()
  expect(patches).toEqual([{ name: 'Revised' }])
  await button('Concurrency limit').click()
  await expect(limit).toHaveValue('7')
  await button('Alpha').click()
  await button('Discard changes').click()
  await expect(name).toHaveValue('Alpha')
})

test('empty and unmatched results fit the visible width of each mobile table', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 })
  const json = { items: [], as_of: '2026-02-10T00:00:00Z' }
  await page.route('**/api/v2/keys', route => route.fulfill({ json }))
  await page.route('**/api/v2/usage', route => route.fulfill({ json }))
  await page.route('**/api/v2/me/overview', route => route.fulfill({ json: { groups: [] } }))
  for (const path of ['usage', 'models', 'keys']) {
    await page.goto(base + path + '?lang=en')
    const region = page.locator('[data-slot="table-container"]').first()
    const message = region.locator('..').getByRole('status')
    await expect(message).toHaveText('No records')
    if (path === 'keys') {
      await page.getByRole('searchbox').fill('absent')
      await expect(message).toHaveText('No matching records')
    }
    const bounds = await region.boundingBox()
    const result = await message.boundingBox()
    expect(result!.x).toBeGreaterThanOrEqual(bounds!.x)
    expect(result!.x + result!.width).toBeLessThanOrEqual(bounds!.x + bounds!.width)
  }
})

test('mobile usage keeps the applied query and returns focus to its trigger', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 })
  await page.route('**/api/v2/me/overview', route => route.fulfill({ json: { groups: [] } }))
  await page.route('**/api/v2/usage*', route => route.fulfill({ json: { items: [] } }))
  await page.goto(base + 'usage?lang=en')
  const trigger = page.getByRole('button', { name: 'Filter calls' })
  await trigger.press('Enter')
  await page.getByRole('textbox', { name: 'Model' }).fill('Orion')
  await page.getByRole('button', { name: 'Apply filters' }).click()
  await expect(trigger).toBeFocused()
  await expect(trigger).toBeInViewport({ ratio: 1 })
  await expect(page.getByText('Model · Orion')).toBeVisible()
  await expect(page.locator('input[name="model"]')).toHaveCount(0)
  await page.getByRole('button', { name: 'Clear filters' }).click()
  await expect(page.getByText('Model · Orion')).toHaveCount(0)
})

test('key creation and cancellation restore page title, focus and position', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 })
  await page.route('**/api/v2/me/overview', route => route.fulfill({ json: { groups: [{ id: '1', name: 'Main' }] } }))
  await page.route('**/api/v2/keys', route => route.fulfill({ json: { items: [] } }))
  await page.goto(base + 'keys?lang=en')
  const create = page.locator('main header').getByRole('link', { name: 'Create key' })
  await create.press('Enter')
  await expect(page).toHaveTitle('Create key · NextAPI')
  await expect(page.getByRole('heading', { level: 1 })).toBeFocused()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await expect(create).toBeFocused()
  await expect(create).toBeInViewport({ ratio: 1 })
  await expect(page.getByRole('heading', { level: 1 })).toBeInViewport({ ratio: 1 })
  await expect(page).toHaveTitle('API keys · NextAPI')
})

test('runtime retries only the named source or all four visible sources', async ({ page }) => {
  const reads: string[] = []
  const sources = ['ingress', 'metrics', 'overview', 'system-events']
  for (const source of sources) await page.route('**/api/v2/admin/' + source, route => {
    reads.push(source)
    return route.fulfill({ status: 503 })
  })
  await page.goto(base + 'admin/ops?lang=en')
  const retries = page.getByRole('button', { name: /^Retry / })
  await expect(retries).toHaveCount(4)
  reads.length = 0
  await page.getByRole('button', { name: 'Retry System events' }).click()
  await expect.poll(() => reads.slice()).toEqual(['system-events'])
  reads.length = 0
  await page.getByRole('button', { name: 'Refresh all data' }).click()
  await expect.poll(() => reads.slice().sort()).toEqual(sources)
})

test('a deep link reveals the current navigation item without scrolling the document', async ({ page }) => {
  for (const width of [1440, 375]) {
    await page.setViewportSize({ width, height: 700 })
    await page.goto(base + 'admin/settings/gateway?lang=en')
    const trigger = page.getByRole('button', { name: 'Open navigation' })
    if (width === 375) await trigger.click()
    const nav = page.getByRole('navigation', { name: 'Main navigation' })
    const active = nav.getByRole('link', { name: 'Gateway' })
    await expect(active).toBeInViewport({ ratio: 1 })
    expect(await page.evaluate(() => window.scrollY)).toBe(0)
    if (width === 375) {
      await page.keyboard.press('Escape')
      await expect(trigger).toBeFocused()
    }
  }
})

test('a batch preview expires even in confirmation and a timed-out write is only checked', async ({ page }) => {
  await page.clock.install()
  let writes = 0
  let checks = 0
  let intent = ''
  await page.route('**/api/v2/admin/accounts?*', route => route.fulfill({ json: { items: [account('1', 'Studio')] } }))
  await page.route('**/api/v2/admin/accounts/batch-preview', async route => {
    const expires = await page.evaluate(() => new Date(Date.now() + 60_000).toISOString())
    return route.fulfill({ json: { affected: 1, expires_at: expires, snapshot: crypto.randomUUID(), revision: '1' } })
  })
  await page.route('**/api/v2/admin/accounts/batches', route => {
    writes++
    intent = route.request().headers()['idempotency-key']!
    return route.fulfill({ status: 504, json: { error: { code: 'timeout' } } })
  })
  await page.route('**/api/v2/operations/**', route => {
    checks++
    expect(route.request().url()).toBe(base + 'api/v2/operations/' + intent + '?operation=batch')
    return route.fulfill({ json: { id: intent, operation: 'place', status: 'committed' } })
  })
  await page.goto(base + 'admin/accounts?lang=en')
  await page.getByRole('row').filter({ hasText: 'Studio' }).getByRole('checkbox').check()
  await page.getByRole('button', { name: 'Batch changes' }).click()
  await page.getByRole('spinbutton', { name: 'Concurrency limit' }).fill('3')
  const preview = page.getByRole('button', { name: 'Preview changes (1)' })
  const apply = page.getByRole('button', { name: 'Apply changes' })
  await preview.click()
  await apply.click()
  await expect(page.getByRole('dialog')).toBeVisible()
  await page.clock.fastForward(61_000)
  await expect(page.getByText(/Preview expired/)).toBeVisible()
  await expect(apply).toHaveCount(0)
  expect(writes).toBe(0)
  await preview.click()
  await apply.click()
  await page.getByRole('dialog').getByRole('button', { name: 'Apply changes' }).click()
  await expect(page.getByText(/Outcome unknown/)).toBeVisible()
  await expect(apply).toBeDisabled()
  expect(writes).toBe(1)
  expect(checks).toBe(1)
})

test('returning from a call restores the filtered review page and row', async ({ page }) => {
  const items = Array.from({ length: 21 }, (_, index) => ({
    id: String(index + 1), call_id: String(index + 101), created_at: new Date().toISOString(),
    reason: 'Meter', status: 'open', requires_input: false,
  }))
  await page.route('**/api/v2/admin/reviews?*', route => route.fulfill({ json: { items, as_of: new Date().toISOString() } }))
  await page.route('**/api/v2/admin/calls/121', route => route.fulfill({ status: 404, json: { error: { code: 'not_found' } } }))
  await page.goto(base + 'admin/reviews?lang=en')
  const search = page.getByLabel('Search current reviews')
  await search.fill('Meter')
  await page.getByRole('button', { name: 'Next', exact: true }).click()
  const call = page.getByRole('link', { name: '#121' })
  await call.click()
  await page.getByRole('link', { name: 'Back to list' }).click()
  await expect(search).toHaveValue('Meter')
  await expect(call).toBeFocused()
})

test('a local reset confirms the displayed window and reloads its replacement', async ({ page }) => {
  const item = account('9', 'Studio')
  const path = '**/api/v2/admin/accounts'
  let current = '21'
  await page.route(path + '?*', route => route.fulfill({ json: { items: [item] } }))
  await page.route(path + '/9', route => route.fulfill({ json: item }))
  await page.route(path + '/activity?*', route => route.fulfill({ json: [] }))
  await page.route(path + '/9/limits', route => route.fulfill({
    json: [{ id: current, period: 'day', ceiling: { currency: 'USD', amount: current } }],
  }))
  await page.route(path + '/9/limits/21/reset', route => {
    current = '22'
    return route.fulfill({ json: { id: current, revision: '1' } })
  })
  await page.goto(base + 'admin/accounts?lang=en')
  await page.getByRole('button', { name: 'Studio', exact: true }).click()
  await page.getByRole('button', { name: 'Concurrency limit', exact: true }).press('Enter')
  await page.getByRole('button', { name: 'Reset local limit' }).click()
  const dialog = page.getByRole('dialog').last()
  await expect(dialog).toContainText('Day window for account #9')
  expect(current).toBe('21')
  await dialog.getByRole('button', { name: 'Reset local limit' }).click()
  await expect(page.getByText('Day · 22 USD')).toBeVisible()
})

test('another reviewer winning a late-payment refund removes the stale approval', async ({ page }) => {
  const amount = { currency: 'USD', scale: 2, minor_units: '150' }
  const order = { ...paidOrder(pendingOrder('12', amount)), status: 'late' }
  let pending = true
  await page.route('**/api/v2/admin/orders?*', route => route.fulfill({ json: { items: [order] } }))
  await page.route('**/api/v2/admin/orders/12/refunds', route =>
    route.fulfill({ json: pending ? [{ id: '15', amount, reason: 'Duplicate' }] : [] }))
  await page.route('**/api/v2/admin/refunds', route => {
    expect(route.request().postDataJSON()).toEqual({ order_id: '12', request_id: '15', reason: 'Checked' })
    pending = false
    return route.fulfill({ status: 409, json: { error: { code: 'conflict' } } })
  })
  await page.goto(base + 'admin/orders?lang=en')
  await page.getByRole('button', { name: '#12' }).click()
  await page.getByLabel('Approval reason').fill('Checked')
  const approve = page.getByRole('button', { name: 'Approve refund' })
  await approve.click()
  const dialog = page.getByRole('dialog').last()
  await expect(dialog).toContainText('#15 for 1.50 USD on order #12')
  expect(pending).toBe(true)
  await dialog.getByRole('button', { name: 'Approve refund' }).click()
  await expect(approve).toHaveCount(0)
  expect(pending).toBe(false)
})

for (const provider of ['tencent', 'aliyun'] as const) {
  test(provider + ' submits one registration challenge and clears it on rejection', async ({ page }) => {
    const proof = crypto.randomUUID()
    const captcha = provider === 'tencent'
      ? { provider, app_id: String(Date.now()) }
      : { provider, region: 'cn', prefix: crypto.randomUUID(), scene_id: crypto.randomUUID() }
    await page.route('**/api/v2/public/integrations', route => route.fulfill({ json: {
      providers: [], methods: [], email_registration: true, captcha,
    } }))
    await page.route('**/TCaptcha.js', route => route.fulfill({ contentType: 'application/javascript',
      body: `window.TencentCaptcha = class {
        constructor(id, callback) { this.show = () => callback({ ret: 0, ticket: '${proof}', randstr: id }) }
      }` }))
    await page.route('**/AliyunCaptcha.js', route => route.fulfill({ contentType: 'application/javascript',
      body: `window.initAliyunCaptcha = ({ element, success }) => {
        document.querySelector(element).onclick = () => success('${proof}')
        document.querySelector(element).textContent = 'Verify now'
      }` }))
    await page.route('**/api/v2/email/requests', route => route.fulfill({ status: 403 }))
    await page.goto(base + 'register?lang=en')
    await page.locator('input[type=email]').fill('test@example.org')
    await page.getByText(provider === 'tencent' ? 'Start verification' : 'Verify now').click()
    await expect(page.getByText('Verification complete')).toBeVisible()
    const request = page.waitForRequest('**/api/v2/email/requests')
    await page.getByRole('button', { name: 'Send code' }).click()
    const { challenge } = (await request).postDataJSON()
    if (provider === 'tencent') expect(JSON.parse(challenge)).toEqual({ ticket: proof, randstr: captcha.app_id })
    else expect(challenge).toBe(proof)
    await expect(page.locator('input[name=challenge]')).toHaveValue('')
  })
}
