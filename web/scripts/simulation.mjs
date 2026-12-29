import assert from 'node:assert/strict'
import { chromium, expect } from '@playwright/test'
import { readFile } from 'node:fs/promises'
import { gzipSync } from 'node:zlib'

let data = ''
for await (const chunk of process.stdin) data += chunk
const { origin, admin, member } = JSON.parse(data)
const browser = await chromium.launch()
try {
  const mobile = { viewport: { width: 390, height: 844 } }
  const operator = await (await browser.newContext(mobile)).newPage()
  const consumer = await browser.newPage(mobile)
  let page = operator
  for (const tab of [operator, consumer]) tab.setDefaultTimeout(8000)
  const assets = []
  const external = []
  page.on('response', response => {
    if (new URL(response.url()).origin !== origin) external.push(response.status())
    if (['stylesheet', 'script'].includes(response.request().resourceType())) {
      assets.push(response.body().then(body => gzipSync(body, { level: 9 }).length))
    }
  })
  const click = name => page.getByRole('button', { name, exact: true }).click()
  const fill = (name, value) => page.getByLabel(name, { exact: false }).first().fill(value)
  async function login(user) {
    await page.goto(origin + '/simulation?lang=en')
    await fill('User name', user.name)
    await fill('Password', user.password)
    await click('Sign in')
  }
  await login(admin)
  await page.getByText('Group and model settings').waitFor()
  page = consumer
  await login(member)
  await page.getByText('Give your user ID', { exact: false }).waitFor()
  const owner = (await page.getByText(member.name+' ·', { exact: false }).innerText()).match(/#(\d+)/)[1]
  page = operator
  await fill('Member ID', owner)
  await fill('Name', 'Browser')
  await page.getByLabel('Platform').selectOption('compatible')
  await click('Create group')
  await fill('Input price', '0.6')
  await fill('Output price', '1.5')
  await fill('Cache read price', '0.1')
  await fill('Flex multiplier', '0.5')
  await click('Publish price')
  for (const name of ['East', 'West']) {
    await page.locator('input[name=name]').last().fill(name)
    await click('Add account')
    await page.getByRole('switch', { name: new RegExp(name) }).waitFor()
  }
  await click('Preview route')
  await page.getByText(/Estimated charge 18(?:\.0+)? USD/).waitFor()
  await page.getByLabel('Service tier').selectOption('flex')
  await click('Preview route')
  await page.getByText(/Estimated charge 9(?:\.0+)? USD/).waitFor()
  await fill('Cached tokens within input', '4')
  await click('Preview route')
  await page.getByText(/Estimated charge 8(?:\.0+)? USD/).waitFor()
  await fill('Group concurrency limit', '3')
  // Hold the response at the network boundary. Editing or pressing Enter
  // while this preview is outstanding must not submit a second version.
  let previews = 0
  let release
  const gate = new Promise(resolve => { release = resolve })
  await page.route('**/api/v2/admin/accounts/batch-preview', async route => {
    previews++
    const response = await route.fetch()
    await gate
    await route.fulfill({ response })
  })
  await click('Preview capacity change')
  try {
    await expect(page.getByLabel('Group concurrency limit')).toBeDisabled()
    await expect(page.getByRole('button', { name: 'Preview capacity change' })).toBeDisabled()
    await page.keyboard.press('Enter')
  } finally {
    release()
  }
  await page.getByText('Accounts affected 2', { exact: false }).waitFor()
  assert.equal(previews, 1)
  await page.getByRole('switch', { name: /East.+4$/ }).waitFor()
  await click('Apply capacity change')
  await page.getByRole('switch', { name: /East.+3$/ }).waitFor()
  await click('Preview route')
  await page.getByText(/^2\. #/).waitFor()
  page = consumer
  await click('Refresh records')
  // The server commits, but the acknowledgement never reaches the page.
  await page.getByLabel('Simulated method').selectOption('wxpay_native')
  await page.route('**/api/v2/orders', async route => {
    assert.equal((await route.fetch()).status(), 201)
    await route.abort()
  }, { times: 1 })
  await click('Create 100 USD simulated order')
  await page.getByRole('alert').waitFor()
  await page.reload()
  await click('Recover order')
  await page.getByText(/Pending.*100\.00 USD/).waitFor()
  await page.reload()
  // The first attempt never reaches the rail. Checking must stay read-only.
  const notice = '**/api/v2/orders/*/notice'
  await page.route(notice, route => route.abort(), { times: 1 })
  await click('Confirm simulated payment')
  await page.getByText(/Payment status is unknown/).waitFor()
  await click('Check payment status')
  await page.getByRole('button', { name: 'Confirm simulated payment' }).waitFor()
  // This time the rail captured funds, but the client missed its response.
  // Reload and a further interrupted lookup must never dispatch another capture.
  let captures = 0
  await page.route(notice, async route => {
    captures++
    assert.equal((await route.fetch()).status(), 200)
    await route.abort()
  })
  await click('Confirm simulated payment')
  await page.getByText(/Payment status is unknown/).waitFor()
  await page.reload()
  await page.route('**/api/v2/orders/*/confirm', route => route.abort(), { times: 1 })
  await click('Check payment status')
  await page.getByText(/Payment status is unknown/).waitFor()
  await expect(page.getByRole('button', { name: 'Cancel order' })).toHaveCount(0)
  await click('Check payment status')
  await page.getByText('100.00000000').waitFor()
  assert.equal(captures, 1)
  await click('Create invocation identity')
  await fill('Message', 'Hello')
  await click('Send')
  await page.getByText('Simulation complete.').waitFor()
  await page.getByText('84.00000000').waitFor()
  const detail = await page.getByText(/Call ID #.+16\.00000000/).innerText()
  assert.equal(await page.getByText(/Cost 8/).count(), 0)
  await click('Revoke')
  await expect(page.getByRole('button', { name: 'Send', exact: true })).toBeDisabled()
  page = operator
  await fill('Call ID', detail.match(/#(\d+)/)[1])
  await click('Inspect')
  await page.getByText(/Cost 8\.00000000/).waitFor()
  await page.getByText('Cached tokens within input · 4', {exact: true}).waitFor()
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  // Render a lost continuation without fabricating any ledger writes.
  await page.route('**/api/v2/admin/calls/*', async route => {
    const response = await route.fetch()
    const diagnostic = await response.json()
    Object.assign(diagnostic.call, { billing_status: 'review', amount: null, units: null, delivery: 'bound' })
    diagnostic.review = { status: 'open', reason: 'continuation', confirmed_units: 32, confirmed_tier: 'flex', requires_input: true, confirmed_input: 10 }
    await route.fulfill({ response, json: diagnostic })
  }, { times: 1 })
  await click('Inspect')
  await page.getByText('Service tier · flex').waitFor()
  const units = page.getByRole('spinbutton', { name: 'Verified tokens' })
  const input = page.getByRole('spinbutton', { name: 'Input tokens' })
  await expect(input).toHaveValue('10')
  await expect(input).not.toBeEditable()
  await expect(units).toHaveAccessibleDescription(/At least 32 tokens/)
  await expect(page.getByRole('button', { name: 'Confirm rejection' })).toHaveCount(0)
  await units.fill('31')
  assert.equal(await units.evaluate(input => input.validity.rangeUnderflow), true)
  await units.fill('32')
  assert.equal(await units.evaluate(input => input.validity.valid), true)
  const other = await operator.context().newPage()
  await other.goto(origin + '/simulation?lang=en')
  await other.getByLabel('Site title').fill('Draft')
  await fill('Site title', 'Published')
  const updated = page.waitForResponse(r => r.url().endsWith('/settings/site') && r.request().method() === 'PATCH')
  await click('Save title')
  assert.equal((await updated).status(), 200)
  await other.getByRole('button', { name: 'Save title' }).click()
  await other.getByText(/This title changed.+Published/).waitFor()
  await expect(other.getByLabel('Site title')).toHaveValue('Draft')
  await other.getByRole('button', { name: 'Use current title' }).click()
  await expect(other.getByLabel('Site title')).toHaveValue('Published')
  await other.close()
  await click('中文')
  await page.getByRole('heading', { name: '仿真工作台' }).waitFor()
  await click('退出')
  await page.getByRole('button', { name: '登录' }).waitFor()
  assert.equal((await page.request.get(origin+'/assets/missing.js')).status(), 404)
  assert.equal((await page.request.get(origin+'/api/v2/me')).status(), 401)
  for (const lang of ['en', 'zh']) {
    const labels = JSON.parse(await readFile(new URL('../src/locales/'+lang+'/simulation.json', import.meta.url), 'utf8'))
    for (const width of [320, 1280]) {
      for (const colorScheme of ['dark', 'light']) {
        const touch = width === 320
        page = await browser.newPage({ viewport: { width, height: 800 }, hasTouch: touch, colorScheme })
        page.setDefaultTimeout(8000)
        const network = await page.context().newCDPSession(page)
        await network.send('Network.enable')
        await network.send('Network.emulateNetworkConditions', {
          offline: false, latency: 250, downloadThroughput: 256 * 1024, uploadThroughput: 64 * 1024,
        })
        const button = name => page.getByRole('button', { name, exact: true })
        const activate = locator => touch ? locator.tap() : locator.press('Enter')
        const fit = async () => {
          const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)
          assert.equal(overflow, 0, [lang, width, colorScheme, overflow].join(' '))
        }
        await page.goto(origin + '/simulation?lang='+lang)
        await page.getByLabel(labels.user).fill(member.name)
        await page.keyboard.press('Tab')
        await expect(page.getByLabel(labels.password)).toBeFocused()
        await page.keyboard.insertText(member.password)
        await fit()
        await activate(button(labels.signin))
        await page.getByRole('heading', { name: labels.balance }).waitFor()
        await expect(page.locator('html')).toHaveAttribute('data-theme', colorScheme)
        await expect(page.locator('html')).toHaveAttribute('lang', lang === 'zh' ? 'zh-CN' : 'en')
        await expect(page.getByLabel(labels.siteTitle)).toHaveCount(0)
        await page.getByLabel(labels.method).selectOption('alipay')
        await activate(button(labels.fund))
        await button(labels.cancelOrder).waitFor()
        await fit()
        await activate(button(labels.cancelOrder))
        await page.getByText(labels.cancelled, { exact: false }).waitFor()
        await activate(button(labels.signout))
        await button(labels.signin).waitFor()
        await expect(page.getByText(/84\.00000000/)).toHaveCount(0)
        await page.close()
      }
    }
  }
  assert.equal(external.length, 0)
  console.log(JSON.stringify({ viewport: 390, slowNetwork: 8, previews, external: 0, assets: assets.length, gzip: (await Promise.all(assets)).reduce((a,b) => a+b, 0) }))
} finally {
  await browser.close()
}
