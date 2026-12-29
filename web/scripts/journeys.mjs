import { expect } from '@playwright/test'

export const routes = {
  login: '/login?returnTo=https%3A%2F%2Fexample.invalid',
  checkout: '/checkout/demo?paid=true',
  accounts: '/admin/accounts',
}

export async function exercise(page, route, english) {
  const text = (zh, en) => (english ? en : zh)
  const button = (name) => page.getByRole('button', { name, exact: true })
  const field = (name) => page.getByLabel(name)
  const dialog = page.getByRole('dialog')
  await expect(page.locator('html')).toHaveAttribute('lang', english ? 'en' : 'zh-CN')
  if (route === 'login') {
    const email = field(text('邮箱', 'Email'))
    await email.press('Enter')
    await expect(email).toBeFocused()
    await expect(email).toHaveAttribute('aria-invalid', 'true')
    await email.fill('preview@example.invalid')
    await page.keyboard.press('Tab')
    await expect(field(text('密码', 'Password'))).toBeFocused()
    await page.keyboard.insertText('演示')
    await page.keyboard.press('Enter')
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(text('下一步验证', 'Verify your identity'))
    await expect(page.getByRole('status')).not.toContainText('example.invalid')
  } else if (route === 'checkout') {
    await expect(page.getByText(/24\.00 USD/)).toBeVisible()
    const card = page.getByRole('radio', { name: text('银行卡', 'Card') })
    if (english) await card.tap()
    else await card.press('Space')
    await expect(card).toBeChecked()
    await page.getByRole('button', { name: /模拟|Simulate/ }).click()
    await expect(page.getByRole('status')).toContainText(/未下单|No order/)
  } else {
    const search = page.getByRole('searchbox')
    await search.fill('12')
    await expect(page.locator('tbody tr')).toHaveCount(1)
    await search.clear()
    const select = (id) => page.getByRole('checkbox').nth(id)
    await select(1).check()
    await button(text('下一页', 'Next')).click()
    await select(1).check()
    const preview = button(text('批改预览 (2)', 'Preview changes (2)'))
    await preview.press('Enter')
    await expect(dialog).toContainText('Pool 01')
    await expect(dialog).toContainText(text('账号已暂停', 'Paused account'))
    await page.keyboard.press('Escape')
    await expect(preview).toBeFocused()
    await preview.click()
    await button(text('应用可用项', 'Apply valid changes')).click()
    await expect(button(text('批改预览 (1)', 'Preview changes (1)'))).toBeVisible()
    await button(text('上一页', 'Previous')).click()
    const edit = button(text('编辑 Pool 01', 'Edit Pool 01'))
    await edit.click()
    const input = dialog.getByRole('textbox')
    await expect(input).toHaveValue('16')
    await input.fill('129')
    const save = button(text('保存更改', 'Save changes'))
    await expect(save).toBeDisabled()
    await input.fill('27')
    await save.click()
    await expect(page.locator('tbody tr').first()).toContainText('27')
    await expect(edit).toBeFocused()
  }
}
