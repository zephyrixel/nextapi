import { randomUUID } from 'node:crypto'
import { chromium } from '@playwright/test'
import { readFileSync } from 'node:fs'
import assert from 'node:assert/strict'

const { origin, users } = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 800 } })
  page.setDefaultTimeout(15000)
  await page.route('**/*', route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort())
  const fits = async () => assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true)
  const login = async user => {
    await page.goto(origin + '/login')
    await page.locator('[name=name]').fill(user.name)
    await page.locator('[name=password]').fill(user.password)
    await page.locator('button[type=submit]').click()
    await page.locator('a[href="/dashboard"]').waitFor()
  }
  await page.goto(origin + '/home')
  await page.locator('a[href="/register"]').waitFor()
  await fits()
  await login(users[0])
  const write = async (path, body) => {
    const response = await page.request.post(origin + '/api/v2/' + path, {
      headers: { Origin: origin, 'Idempotency-Key': randomUUID() }, data: body,
    })
    assert.ok(response.ok(), String(response.status()))
    return response.json()
  }
  const member = (await (await page.request.get(origin + '/api/v2/admin/users?name=member')).json()).items[0]
  const group = await write('admin/groups', {
    name: 'Workspace', platform: 'openai', models: ['catalog'], member_ids: [member.id], mixed: false,
  })
  await write('admin/announcements', {
    title: 'Members', body: 'Workspace is ready', group_id: group.id, expires_at: '2100-01-01T00:00:00Z',
  })
  await page.goto(origin + '/admin/ops')
  await page.locator('time').waitFor()
  await fits()
  await page.context().clearCookies()
  await login(users[1])
  await page.locator('a[href="/dashboard"]').click()
  await page.getByText('Workspace is ready').waitFor()
  await page.getByRole('button', { name: /标为已读|Mark as read/ }).click()
  await page.getByText(/^(已读|Read)$/).waitFor()
  await fits()
  await page.locator('a[href="/keys"]').click()
  await page.locator('[name=label]').fill('Notebook')
  await page.locator('[name=addresses]').fill('127.0.0.0/8')
  await page.locator('button[type=submit]').click()
  await page.locator('code.select-all').first().waitFor()
  await page.getByRole('button', { name: /完成|Done/ }).click()
  await page.getByText('127.0.0.0/8').waitFor()
  await fits()
  await page.locator('a[href^="/keys/"]').click()
  await page.waitForURL(/\/keys\/\d+$/)
  const addresses = page.locator('[name=addresses]')
  assert.equal(await addresses.inputValue(), '127.0.0.0/8')
  await addresses.fill('127.0.0.1')
  const updated = page.waitForResponse(res => res.request().method() === 'PATCH' && res.url().includes('/api/v2/keys/'))
  await page.locator('button[type=submit]').click()
  assert.equal((await updated).status(), 200)
  await page.waitForURL(origin + '/keys')
  await page.getByText('127.0.0.1/32').waitFor()
  page.once('dialog', dialog => dialog.accept())
  await page.getByRole('button', { name: /撤销|Revoke/ }).click()
  await page.getByText(/已停用|Inactive/).waitFor()
  await page.goto(origin + '/profile')
  await page.locator('[name=name]').fill('Member')
  await page.locator('button[type=submit]').click()
  await page.getByRole('status').waitFor()
  await fits()
  await page.goto(origin + '/auth/callback')
  await page.getByRole('heading', { name: 'Member' }).waitFor()
} finally {
  await browser.close()
}
