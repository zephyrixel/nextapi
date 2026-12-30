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
    await expect(status).toContainText('pending')
    await button(text('向渠道核实付款', 'Check payment')).click()
    await expect(status).toContainText('paid')
  } else {
    const checks = button(text('检查连接', 'Check connection'))
    await expect(checks).toHaveCount(2)
    await expect(checks.last()).toBeDisabled()
    await checks.first().click()
    const account = page.getByRole('listitem').filter({ has: page.getByRole('heading', { name: 'A · openai' }) })
    await expect(account.getByRole('status')).toContainText('healthy')
  }
}
