import { chromium } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const { origin, users, member } = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 800 } })
  page.setDefaultTimeout(12000)
  await page.route('**/*', route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort())
  page.on('dialog', dialog => dialog.accept())
  const go = path => page.goto(origin + path + '?lang=en')
  const field = name => page.locator('[name="' + name + '"]')
  const button = name => page.getByRole('button', { name, exact: true })
  const fits = async () => assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  async function write(path, click, expected = 204) {
    const response = page.waitForResponse(r => r.request().method() !== 'GET' && r.url().endsWith('/api/v2/' + path))
    await click()
    const result = await response
    assert.equal(result.status(), expected, path)
    return result
  }
  async function login(user) {
    await go('/login')
    await field('name').fill(user.name)
    await field('password').fill(user.password)
    await page.locator('button[type=submit]').click()
    await page.locator('a[href="/dashboard"]').waitFor()
  }

  // External resources are blocked. A missing challenge must never queue mail.
  await go('/register')
  await page.getByText(/Could not load the verification widget/).waitFor()
  await page.locator('input[type=email]').fill(randomUUID() + '@example.org')
  await write('email/requests', () => button('Send code').click(), 403)
  await login(users[0])
  await go('/admin/groups')
  await page.getByText('Create group', { exact: true }).first().click()
  await field('name').fill('Studio')
  await field('platform').selectOption('openai')
  await field('models').fill('public')
  await field('members').fill(member)
  const group = await (await write('admin/groups', () => button('Create group').click(), 201)).json()
  await field('margin').waitFor()
  await fits()
  await go('/admin/accounts')
  await page.locator('summary').filter({ hasText: 'Add OAuth account' }).click()
  await field('name').fill('Studio account')
  await write('admin/accounts', () => button('Add OAuth account').click(), 201)
  await page.locator('summary').filter({ hasText: 'Change concurrency limits' }).click()
  await field('selected').check()
  await page.locator('form').filter({ has: field('selected') }).locator('[name=capacity]').fill('3')
  const apply = page.locator('form').filter({ has: field('selected') }).locator('button[type=submit]')
  await write('admin/accounts/batch-preview', () => apply.click(), 200)
  await write('admin/accounts/batches', () => button('Apply valid changes').click(), 200)
  await fits()

  await go('/admin/pricing')
  await field('amount').fill('1')
  await field('from').fill('2025-01-01T00:00')
  await field('to').fill('2099-01-01T00:00')
  await write('admin/prices', () => button('Publish').click(), 201)
  await fits()
  await go('/admin/billing')
  const grant = page.locator('form').filter({ has: field('daily') })
  await grant.locator('[name=user]').fill(member)
  await field('group').fill(group.id)
  await field('days').fill('2')
  await field('daily').fill('20')
  const plan = await (await write('admin/subscriptions', () => grant.locator('button').click(), 201)).json()
  await go('/admin/subscriptions')
  for (const action of ['Revoke', 'Restore']) {
    await write('admin/subscriptions/' + plan.id, () => button(action).click())
  }
  await button('Revoke').waitFor()
  await fits()
  await go('/admin/vouchers')
  await field('amount').fill('2.50')
  await field('owner').fill(member)
  await field('expires').fill('2099-01-01T00:00')
  await write('admin/vouchers', () => button('Issue voucher').click(), 201)
  const code = await page.locator('code.select-all').innerText()
  await button('Done').click()
  await page.context().clearCookies()
  await login(users[1])
  await go('/redeem')
  await field('code').fill(code)
  await write('vouchers/redeem', () => page.locator('button[type=submit]').click(), 200)
  await go('/wallet')
  await page.getByText(/#\d+ · 2\.5/).waitFor()
  await fits()
  await go('/subscriptions')
  await page.getByText(/Group #\d+ · Active/).waitFor()
  await fits()
} finally {
  await browser.close()
}
