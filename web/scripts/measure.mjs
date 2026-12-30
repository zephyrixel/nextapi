import assert from 'node:assert/strict'
import { gzipSync } from 'node:zlib'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { build, preview } from 'vite'
import { chromium } from '@playwright/test'
import { exercise, routes } from './journeys.mjs'

const output = '../target/m0/web'
const limits = { login: 150, checkout: 150, accounts: 350 }
const blocked = {
  login: /AdminLayout|react-table|react-form|features\/(accounts|checkout)|PaymentStep/,
  checkout: /AdminLayout|react-table|react-form|features\/accounts|PaymentStep/,
  accounts: /features\/(checkout|settings)|PaymentStep|accounts\/Editor|react-form|react-hook-form/,
}

async function measure(mode, browser) {
  const { output: assets } = await build({ mode, logLevel: 'error' })
  const manifest = JSON.parse(await readFile('dist/.vite/manifest.json', 'utf8'))
  const files = {}
  for (const asset of assets) {
    if (asset.fileName.startsWith('.vite/')) continue
    const data = await readFile('dist/' + asset.fileName)
    files[asset.fileName] = { bytes: data.length, gzip: gzipSync(data, { level: 9 }).length }
  }
  const summary = {
    mode,
    browser: browser.version(),
    total: Object.values(files).reduce((n, f) => n + f.bytes, 0),
    pages: [],
  }
  const server = await preview({ mode, preview: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
  try {
    for (const [name, url] of Object.entries(routes)) {
      for (const mobile of [false, true]) {
        const page = await browser.newPage({
          viewport: mobile ? { width: 320, height: 740 } : { width: 1280, height: 800 },
          hasTouch: mobile,
          colorScheme: mobile ? 'dark' : 'light',
        })
        page.setDefaultTimeout(5000)
        const session = await page.context().newCDPSession(page)
        await session.send('Performance.enable')
        await session.send('Network.enable')
        await session.send('Network.emulateNetworkConditions', {
          offline: false,
          latency: 20,
          downloadThroughput: 1250000,
          uploadThroughput: 1250000,
        })
        const requests = new Set()
        const errors = []
        page.on('pageerror', (e) => errors.push(e.message))
        page.on('request', (request) => {
          const u = new URL(request.url())
          if (u.pathname.startsWith('/assets/')) requests.add(u.pathname.slice(1))
          const probe = name === 'accounts' && u.pathname === '/api/v2/admin/accounts/1/health' && request.method() === 'POST'
          const confirm = name === 'checkout' && u.pathname === '/api/v2/orders/1/confirm' && request.method() === 'POST'
          if (u.hostname !== '127.0.0.1' || (request.method() !== 'GET' && !confirm && !probe)) errors.push('Unexpected network request')
        })
        const location = new URL(url, server.resolvedUrls.local[0])
        location.searchParams.set('lang', mobile ? 'en' : 'zh')
        await page.route('**/api/v2/public/integrations', route => route.fulfill({
          json: { enabled: true, providers: [], methods: [] },
        }))
        if (name === 'accounts') {
          const health = { status: 'unknown', expires_at: new Date(Date.now() + 3600000).toISOString() }
          await page.route('**/api/v2/admin/groups', route => route.fulfill({ json: { items: [] } }))
          await page.route('**/api/v2/admin/accounts', route => route.fulfill({ json: { items: [
            { id: '1', name: 'A', enabled: true, platform: 'openai', access_mode: 'oauth', configured: true },
            { id: '2', name: 'B', enabled: false, platform: 'claude', access_mode: 'oauth', configured: true },
          ] } }))
          await page.route('**/api/v2/admin/accounts/*/monitor', route => route.fulfill({
            json: { revision: '1', candidate_revision: '1', samples: [], proxies: [] },
          }))
          await page.route('**/api/v2/admin/accounts/*/authorization', route => route.fulfill({
            json: { health: route.request().url().endsWith('/1/authorization') ? health : { ...health, status: 'unknown' }, pauses: [] },
          }))
          await page.route('**/api/v2/admin/accounts/1/health', route => {
            health.status = 'healthy'
            return route.fulfill({ json: health })
          })
        }
        if (name === 'checkout') {
          let status = 'pending'
          await page.route(url => ['/api/v2/orders/1', '/api/v2/orders/1/confirm'].includes(url.pathname), route => {
            if (route.request().method() === 'POST') status = 'paid'
            return route.fulfill({ json: {
              id: '1', status, total: { currency: 'USD', minor_units: '10000', scale: 2 },
            } })
          })
        }
        await page.goto(location.href)
        await page.locator('main h1').waitFor({ timeout: 8000 })
        const ready = await page.evaluate(
          () =>
            new Promise((resolve) =>
              requestAnimationFrame(() => requestAnimationFrame(() => resolve(Math.round(performance.now())))),
            ),
        )
        const { metrics } = await session.send('Performance.getMetrics')
        const ms = (metric) => Math.round(metrics.find((m) => m.name === metric).value * 1000)
        const cold = [...requests]
        const graph = new Set()
        function visit(id) {
          const entry = manifest[id]
          if (graph.has(entry.file)) return
          graph.add(entry.file)
          for (const css of entry.css ?? []) graph.add(css)
          for (const key of entry.imports ?? []) visit(key)
        }
        for (const [key, item] of Object.entries(manifest)) {
          if (item.isEntry || requests.has(item.file)) visit(key)
        }
        assert.deepEqual(graph, requests, name)
        const modules = assets
          .filter((item) => item.type === 'chunk' && requests.has(item.fileName))
          .flatMap((item) => item.moduleIds)
        assert(!modules.some((id) => blocked[name].test(id)), `${name} loaded unrelated code`)
        const bytes = (list, pattern) =>
          list.filter((path) => pattern.test(path)).reduce((n, path) => n + files[path].gzip, 0)
        const result = {
          name,
          mobile,
          ready,
          script: ms('ScriptDuration'),
          compile: ms('V8CompileDuration'),
          task: ms('TaskDuration'),
          js: bytes(cold, /\.js$/),
          css: bytes(cold, /\.css$/),
          font: bytes(cold, /\.woff2?$/),
          cold,
        }
        if (mode === 'production') assert(result.js <= limits[name] * 1024, name + ' over budget')
        if (mobile) await page.getByRole('button', { name: 'Compact' }).click()
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), name + ' overflow')
        await page.screenshot({ path: `${output}/${mode}-${name}-${mobile ? 'en' : 'zh'}.png`, fullPage: true })
        await page.addScriptTag({ path: 'node_modules/axe-core/axe.min.js' })
        const issues = await page.evaluate(async () => {
          const report = await window.axe.run(document, {
            runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21aa'] },
          })
          return report.violations.map((v) => [v.id, v.nodes.map((n) => n.target)])
        })
        assert.deepEqual(issues, [])
        result.issues = issues
        await exercise(page, name, mobile)
        assert(
          await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
          name + ' interaction overflow',
        )
        const extra = [...requests].filter((file) => !cold.includes(file))
        result.extra = extra
        result.extraJs = bytes(extra, /\.js$/)
        await page.getByRole('button', { name: mobile ? '中文' : 'English' }).click()
        await page.locator(`html[lang="${mobile ? 'zh-CN' : 'en'}"]`).waitFor()
        assert.deepEqual(errors, [])
        summary.pages.push(result)
        await page.close()
      }
    }
    await writeFile(`${output}/${mode}.json`, JSON.stringify({ ...summary, files, manifest }, null, 2))
    console.log(mode, summary.pages.map((p) => p.js).join(' '))
    return summary
  } finally {
    await server.close()
  }
}

await mkdir(output, { recursive: true })
const browser = await chromium.launch()
try {
  const modes = process.argv.length > 2 ? process.argv.slice(2) : ['suite', 'hook', 'production']
  const reports = []
  for (const mode of modes) reports.push(await measure(mode, browser))
  await writeFile(output + '/report.json', JSON.stringify(reports, null, 2) + '\n')
} finally {
  await browser.close()
}
