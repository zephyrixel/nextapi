import { chromium, expect } from '@playwright/test'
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
  const dialog = page.getByRole('dialog')
  const submit = () => page.locator('button[type=submit]').click()
  async function confirm(name) {
    await button(name).click()
    await dialog.getByRole('button', { name, exact: true }).click()
  }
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

  for (const response of [await go('/models'), await page.reload()]) {
    assert.equal(response.status(), 200)
    assert.match(response.headers()['content-type'], /^text\/html/)
  }
  await page.locator('main h1').first().waitFor()

  // External resources are blocked. A missing challenge must never queue mail.
  await go('/register')
  await page.getByText(/Could not load the verification widget/).waitFor()
  await page.locator('input[type=email]').fill(randomUUID() + '@example.org')
  await write('email/requests', () => button('Send code').click(), 403)
  await login(users[0])
  await go('/admin/audit')
  for (const days of ['90', '']) {
    await field('retention_days').fill(days)
    await button('Save').click()
    await expect(dialog).toContainText(days ? 'older than 90 days' : 'Stop automatic deletion')
    await dialog.getByRole('button', { name: 'Save' }).click()
    await page.getByText(days ? 'Audit events are kept for 90 days.' : 'Audit events are kept indefinitely.').waitFor()
    await fits()
  }
  await go('/admin/ops')
  await button('Maintenance').click()
  await button('Backups').click()
  await page.getByText('Online', { exact: true }).waitFor()
  await write('admin/ops/backup', () => confirm('Request backup'), 202)
  await page.getByText('Queued', { exact: true }).waitFor()
  await expect(button('Request backup')).toBeDisabled()
  await fits()

  await go('/admin/orders')
  await page.getByText(/Search orders in accessible instances/).waitFor()
  await go('/admin/groups')
  await button('Create group').click()
  await field('name').fill('Studio')
  await field('platform').selectOption('openai')
  await field('models').fill('public')
  await field('member_ids').fill(member)
  const group = await (await write('admin/groups', submit, 201)).json()
  await dialog.getByText('public', { exact: true }).waitFor()
  await fits()

  await go('/admin/channels')
  await field('oauth_only').check()
  await field('privacy').check()
  await write('admin/groups/' + group.id + '/dispatch', () => button('Save policy').click())
  await page.reload()
  await expect(field('oauth_only')).toBeChecked()
  await expect(field('privacy')).toBeChecked()
  await expect(field('antigravity_only')).not.toBeChecked()
  await fits()

  await go('/admin/accounts')
  await button('Add account').click()
  await dialog.getByLabel('Platform').selectOption('openai')
  await dialog.getByLabel('Access method').selectOption('oauth')
  await field('group_ids').selectOption(group.id)
  await field('name').fill('Studio account')
  await write('admin/accounts', submit, 201)
  await dialog.getByRole('button', { name: 'Concurrency limit' }).press('Enter')
  await dialog.getByText('Local account limits').waitFor()
  await expect(dialog.getByText('In use', { exact: true })).toBeVisible()
  await fits()
  await page.keyboard.press('Escape')
  await page.getByRole('row').filter({ hasText: 'Studio account' }).getByRole('checkbox').check()
  await button('Batch changes').click()
  await page.getByRole('spinbutton', { name: 'Concurrency limit' }).fill('3')
  await write('admin/accounts/batch-preview', () => button('Preview changes (1)').click(), 200)
  await write('admin/accounts/batches', () => confirm('Apply changes'), 200)
  await fits()

  await go('/admin/pricing')
  await field('amount').fill('1')
  await field('from').fill('2025-01-01T00:00')
  await field('to').fill('2099-01-01T00:00')
  await write('admin/prices', () => confirm('Publish'), 201)
  await fits()
  await go('/admin/subscriptions')
  const grant = 'Grant or extend subscription'
  await button(grant).click()
  await field('user_id').fill(member)
  await field('group_id').fill(group.id)
  await field('days').fill('2')
  await field('daily').fill('20')
  const plan = await (await write('admin/subscriptions', () => confirm(grant), 201)).json()
  await page.getByRole('table').getByRole('button', { name: new RegExp('#' + member) }).click()
  for (const action of ['Revoke', 'Restore subscription']) {
    await write('admin/subscriptions/' + plan.id, () => confirm(action))
  }
  await button('Revoke').waitFor()
  await fits()
  await go('/admin/vouchers')
  await button('Issue voucher').click()
  await field('amount').fill('2.50')
  await field('beneficiary').fill(member)
  await field('expires_at').fill('2099-01-01T00:00')
  await write('admin/vouchers', () => confirm('Issue voucher'), 201)
  const code = await page.locator('code.select-all').innerText()
  await button('Done').click()
  const [download] = await Promise.all([
    page.waitForEvent('download'),
    page.getByRole('link', { name: /Download all voucher records/ }).press('Enter'),
  ])
  const records = readFileSync(await download.path(), 'utf8')
  assert.ok(!records.includes(code))
  assert.equal(JSON.parse(records.trim()).beneficiary, member)
  await download.delete()
  await page.context().clearCookies()
  await login(users[1])
  await go('/orders')
  await page.getByRole('link', { name: 'Back to wallet' }).waitFor()
  await go('/referrals')
  await expect(button('Transfer to wallet')).toBeDisabled()
  await fits()
  await go('/redeem')
  await field('code').fill(code)
  await write('vouchers/redeem', submit, 200)
  await go('/wallet')
  await expect(page.locator('main dl').first()).toContainText('2.5')
  await fits()
  await go('/subscriptions')
  await page.getByText('Active', { exact: true }).waitFor()
  await fits()
} finally {
  await browser.close()
}
