import { expect, test } from '@playwright/test'
import { createServer, type ViteDevServer } from 'vite'

let server: ViteDevServer
let url: string

test.beforeAll(async () => {
  server = await createServer({ server: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
  await server.listen()
  url = new URL('tests/ui.html', server.resolvedUrls!.local[0]).href
})

test.afterAll(async () => { await server.close() })
test.afterEach(async ({ page }) => { expect(await page.pageErrors()).toEqual([]) })

test('form controls preserve accessible names, descriptions and disabled state', async ({ page }) => {
  await page.goto(url)
  const save = page.getByRole('button', { name: 'Saving' })
  await expect(save).toBeDisabled()
  await expect(save).toHaveAttribute('aria-busy', 'true')
  const name = page.getByRole('textbox', { name: 'Name' })
  await expect(name).toHaveAccessibleDescription('Policy Required Too short')
  await expect(name).toHaveAttribute('aria-invalid', 'true')
  await expect(name).toHaveJSProperty('required', true)
  const enabled = page.getByRole('switch', { name: 'Enabled' })
  await enabled.press('Space')
  await expect(enabled).toBeChecked()
  await expect(page.getByRole('alert')).toContainText('Failed')
  await expect(page.getByRole('button', { name: 'Retry' })).toBeVisible()
})

test('keyboard menu skips unavailable actions and returns focus', async ({ page }) => {
  await page.goto(url)
  const trigger = page.getByRole('button', { name: 'Options' })
  await trigger.press('ArrowDown')
  await expect(page.getByRole('menuitem', { name: 'First' })).toBeFocused()
  await expect(page.getByRole('menuitem', { name: /Second/ })).toBeDisabled()
  await page.keyboard.press('ArrowDown')
  await expect(page.getByRole('menuitem', { name: 'Last' })).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('switch')).toBeChecked()
  await expect(trigger).toBeFocused()
})

test('narrow dialog has a localized close action and restores focus', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 600 })
  await page.goto(url + '?lang=zh')
  const trigger = page.getByRole('button', { name: 'Open' })
  await trigger.click()
  const dialog = page.getByRole('dialog', { name: 'Editor' })
  await expect(dialog).toHaveAccessibleDescription('Edit the name')
  await expect(dialog.getByRole('button', { name: '关闭' })).toBeFocused()
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(trigger).toBeFocused()
})

test('server sort and page selection preserve row order and old revisions', async ({ page }) => {
  await page.goto(url)
  const table = page.getByRole('table', { name: 'Items' })
  await table.getByRole('button', { name: 'Name' }).click()
  await expect(table.getByRole('columnheader', { name: 'Name' })).toHaveAttribute('aria-sort', 'ascending')
  await expect(table.getByRole('row').nth(1)).toContainText('B')
  const all = table.getByLabel('Select current page')
  await expect(all).toHaveJSProperty('indeterminate', true)
  await all.click()
  const selected = page.getByLabel('Selected')
  await expect(selected).toContainText('["A","2"]')
  await expect(selected).toContainText('["B","3"]')
  await all.click()
  await expect(selected).toHaveText('[["off-page","1"]]')
})

test('snapshot selection excludes new rows and disables stale writes', async ({ page }) => {
  await page.goto(url)
  await page.getByText('Snapshot').click()
  await expect(page.getByLabel('Select row C')).toBeDisabled()
  await expect(page.getByLabel('Select row C')).not.toBeChecked()
  await page.getByLabel('Select current page').click()
  await expect(page.getByLabel('Selected')).toHaveText('2')
  await page.getByText('Stale', { exact: true }).click()
  await expect(page.getByLabel('Select row A')).toBeDisabled()
  await page.getByText('Error', { exact: true }).click()
  await expect(page.getByRole('table').getByRole('alert')).toHaveText('Unavailable')
  await expect(page.getByLabel('Select row A')).toHaveCount(0)
  await page.getByText('Empty', { exact: true }).click()
  await expect(page.getByRole('table').getByRole('status')).toHaveText('No records')
})
