import { randomUUID } from 'node:crypto'
import { chromium } from '@playwright/test'
import { createInterface } from 'node:readline'
import assert from 'node:assert/strict'

const input = createInterface({ input: process.stdin })[Symbol.asyncIterator]()
const { origin, users } = JSON.parse((await input.next()).value)
const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 360, height: 800 } })
  page.setDefaultTimeout(15000)
  await page.addInitScript(() => localStorage.setItem('nextapi.language', 'en'))
  const button = name => page.getByRole('button', { name, exact: true })
  await page.route('**/*', route => new URL(route.request().url()).origin === origin ? route.continue() : route.abort())
  const fits = async () => assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true)
  const login = async user => {
    await page.goto(origin + '/login')
    await page.locator('[name=name]').fill(user.name)
    await page.locator('[name=password]').fill(user.password)
    await page.locator('button[type=submit]').click()
    await page.locator('a[href="/dashboard"]').waitFor()
  }
  const home = await page.goto(origin + '/home')
  assert.equal(home?.status(), 200, 'Build nextapi with --features embed-web after building web/')
  await page.locator('main a[href="/register"]').waitFor()
  await fits()
  await login(users[0])
  const write = async (path, body) => {
    const response = await page.request.post(origin + '/api/v2/' + path, {
      headers: { Origin: origin, 'Idempotency-Key': randomUUID() }, data: body,
    })
    assert.ok(response.ok(), String(response.status()))
    return response.json()
  }
  const invite = await write('admin/vouchers', {
    registration_only: true, amount: { amount: '7', currency: 'USD' }, expires_at: '2099-01-01T00:00:00Z',
  })
  const member = (await (await page.request.get(origin + '/api/v2/admin/users?name=member')).json()).items[0]
  const group = await write('admin/groups', {
    name: 'Workspace', platform: 'openai', models: ['catalog'], member_ids: [member.id], mixed: false,
  })
  await write('admin/announcements', {
    title: 'Members', body: 'Workspace is ready', group_id: group.id, expires_at: '2100-01-01T00:00:00Z',
  })
  await page.goto(origin + '/admin/ops')
  await page.getByText('Dependencies ready').waitFor()
  await fits()
  await page.context().clearCookies()
  await page.goto(origin + '/register?lang=en')
  await page.getByText('Workspace agreement').waitFor()
  await page.locator('input[type=email]').fill(randomUUID() + '@example.org')
  const invitation = page.locator('[name=invitation]')
  assert.ok(await invitation.evaluate(node => node.validity.valueMissing))
  await invitation.fill(invite.delivery)
  await page.getByRole('button', { name: 'Check invitation' }).click()
  await page.getByText(/Signup credit .*7.* USD/).waitFor()
  const terms = page.locator('[name=terms]')
  assert.ok(await terms.evaluate(node => node.validity.valueMissing))
  await terms.check()
  await fits()
  await page.getByRole('button', { name: 'Send code' }).click()
  await page.locator('[name=code]').waitFor()
  await page.locator('[name=code]').fill((await input.next()).value)
  await page.locator('[name=password]').fill(randomUUID())
  await page.locator('button[type=submit]').click()
  await page.getByText(/Registration complete/).waitFor()
  await login(users[1])
  await page.locator('a[href="/dashboard"]').click()
  await button('Messages, announcements and availability').click()
  await page.getByText('Workspace is ready').waitFor()
  await page.getByRole('button', { name: /标为已读|Mark as read/ }).click()
  await page.getByText(/^(已读|Read)$/).waitFor()
  await fits()
  await page.goto(origin + '/keys')
  const download = page.locator('a[download]')
  await download.waitFor()
  assert.equal(await download.getAttribute('download'), 'endpoint.sh')
  assert.equal(decodeURIComponent((await download.getAttribute('href')).split(',')[1]),
    `export OPENAI_BASE_URL="${origin}/v1"\n`)
  await page.locator('select[aria-label="Environment"]').selectOption('windows')
  await page.locator('select').filter({ has: page.locator('option[value="/backend-api/codex"]') }).selectOption('/backend-api/codex')
  assert.equal(await download.getAttribute('download'), 'endpoint.ps1')
  assert.equal(decodeURIComponent((await download.getAttribute('href')).split(',')[1]),
    `$env:OPENAI_BASE_URL = "${origin}/backend-api/codex"\n`)
  await page.locator('a[href="/keys?create=1"]').click()
  await page.locator('[name=group_ids]').selectOption(group.id)
  await page.locator('[name=label]').fill('Notebook')
  await page.locator('[name=address_policy]').fill('127.0.0.0/8')
  await button('Create key').click()
  await page.locator('code.block.select-all').waitFor()
  await button('Done').click()
  await fits()
  const detail = page.locator('a[href^="/keys/"]')
  await detail.click()
  await page.waitForURL(/\/keys\/\d+$/)
  const addresses = page.locator('[name=address_policy]')
  assert.equal(await addresses.inputValue(), '127.0.0.0/8')
  await addresses.fill('127.0.0.1')
  const updated = page.waitForResponse(res => res.request().method() === 'PATCH' && res.url().includes('/api/v2/keys/'))
  await page.locator('button[type=submit]').click()
  assert.equal((await updated).status(), 200)
  await button('Done').click()
  await detail.click()
  assert.equal(await addresses.inputValue(), '127.0.0.1/32')
  await button('Revoke').click()
  await page.getByRole('alertdialog').getByRole('button', { name: 'Revoke' }).click()
  await page.getByText('Inactive', { exact: true }).waitFor()
  await page.goto(origin + '/auth/bind')
  await page.locator('main a[href="/profile"]').click()
  await page.locator('[name=name]').fill('Member')
  await page.locator('form').filter({ has: page.locator('[name=name]') }).getByRole('button', { name: 'Save' }).click()
  await page.getByText('Saved', { exact: true }).waitFor()
  await fits()
  await page.goto(origin + '/auth/callback')
  await page.getByRole('heading', { name: 'Member' }).waitFor()
} finally {
  process.stdin.destroy()
  await browser.close()
}
