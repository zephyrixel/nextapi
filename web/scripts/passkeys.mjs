import { chromium } from '@playwright/test'
import { readFileSync } from 'node:fs'

const input = JSON.parse(readFileSync(0, 'utf8'))
const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  const cdp = await page.context().newCDPSession(page)
  await cdp.send('WebAuthn.enable')
  await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: {
      protocol: 'ctap2', transport: 'internal', hasResidentKey: true,
      hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true,
    },
  })
  await page.goto(input.origin)
  await page.evaluate(async ({ account, user }) => {
    async function api(path, body, status = 200, method = body == null ? 'GET' : 'POST') {
      const res = await fetch('/api/v2/' + path, {
        method, headers: { 'Content-Type': 'application/json', 'Idempotency-Key': crypto.randomUUID() },
        body: JSON.stringify(body),
      })
      if (res.status !== status) throw Error(path + ' ' + res.status)
      if (status < 204) return res.json()
    }
    await api('sessions', account, 201)
    const devices = 'me/passkeys'
    const registration = await api(devices + '/register', {})
    const creation = PublicKeyCredential.parseCreationOptionsFromJSON(registration.options.publicKey)
    const credential = await navigator.credentials.create({ publicKey: creation })
    await api(devices + '/finish', { flow: registration.flow, credential, name: 'Laptop' }, 204)
    const [device] = await api(devices)
    if (!device.matches_site || device.rp !== location.hostname) throw Error('wrong site')
    await api(devices + '/' + device.id, 'Desktop', 204, 'PUT')
    for (const mismatch of [true, false]) {
      const login = await api('passkeys/login', { name: account.name })
      const publicKey = PublicKeyCredential.parseRequestOptionsFromJSON(login.options.publicKey)
      const assertion = (await navigator.credentials.get({ publicKey })).toJSON()
      if (mismatch) {
        const data = JSON.parse(atob(assertion.response.clientDataJSON.replaceAll('-', '+').replaceAll('_', '/')))
        data.origin = 'https://other.invalid'
        assertion.response.clientDataJSON = btoa(JSON.stringify(data)).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '')
      }
      await api('passkeys/finish', { flow: login.flow, credential: assertion }, mismatch ? 401 : 201)
    }
    const [used] = await api(devices)
    if ((await api('me')).id !== user || used.name !== 'Desktop' || !used.used_at) throw Error('wrong identity')
    await api(devices + '/' + device.id, undefined, 204, 'DELETE')
    if ((await api(devices)).length) throw Error('device retained')
    await api('passkeys/login', { name: account.name }, 401)
  }, input)
} finally {
  await browser.close()
}
