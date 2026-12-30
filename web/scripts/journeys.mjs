import { expect } from '@playwright/test'

export const routes = {
  login: '/login?returnTo=https%3A%2F%2Fexample.invalid',
  checkout: '/checkout/1?paid=true',
  accounts: '/admin/accounts',
}

export async function exercise(page, route, english) {
  const text = (zh, en) => (english ? en : zh)
  const button = (name) => page.getByRole('button', { name, exact: true })
  const field = (name) => page.getByLabel(name)
  await expect(page.locator('html')).toHaveAttribute('lang', english ? 'en' : 'zh-CN')
  if (route === 'login') {
    const name = field(text('用户名', 'Username'))
    await name.press('Enter')
    await expect(name).toBeFocused()
    await expect(name).toHaveAttribute('aria-invalid', 'true')
    await name.fill('preview')
    await name.press('Enter')
    await expect(field(text('密码', 'Password'))).toBeFocused()
    await expect(field(text('密码', 'Password'))).toHaveAttribute('aria-invalid', 'true')
    await expect(page).toHaveURL(/\/login\?/)
  } else if (route === 'checkout') {
    const status = page.getByRole('status')
    await expect(status).toContainText(text('待付款', 'Awaiting payment'))
    await button(text('核实付款', 'Check payment')).click()
    await expect(status).toContainText(text('已付款', 'Paid'))
    await expect(status).toContainText(text('已发放', 'Granted'))
  } else {
    const check = button(text('检查连接', 'Check connection'))
    await expect(check).toHaveCount(0)
    await button('A').click()
    await button(text('授权', 'Authorization')).click()
    await check.click()
    await expect(page.getByText('healthy', { exact: true })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(button('A')).toBeFocused()
    await button(text('新增账号', 'Add account')).click()
    const dialog = page.getByRole('dialog')
    const platform = dialog.getByRole('combobox', { name: text('平台', 'Platform') })
    await platform.selectOption('openai')
    await dialog.getByRole('combobox', { name: text('接入方式', 'Access method') }).selectOption('oauth')
    const capacity = dialog.getByRole('spinbutton', { name: text('并发上限', 'Concurrency limit') })
    await expect(capacity).toBeVisible()
    await platform.selectOption('')
    await expect(capacity).toHaveCount(0)
    await page.keyboard.press('Escape')
  }
}
