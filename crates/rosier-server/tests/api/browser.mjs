// Run Chrome with an isolated trust store. The DevTools pipe is private to
// this child. No debugging listener, certificate override or Web storage.
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'

const chrome = spawn(process.env.CHROME || 'google-chrome', [
  '--headless', '--no-first-run', '--disable-background-networking',
  '--user-data-dir=' + process.env.HOME + '/chrome', '--remote-debugging-pipe',
  'about:blank'
], { stdio: ['ignore', 'ignore', 'ignore', 'pipe', 'pipe'] })

let next = 0
let buffer = ''
const requests = new Map()
chrome.stdio[4].setEncoding('utf8')
chrome.stdio[4].on('data', chunk => {
  buffer += chunk
  const messages = buffer.split('\0')
  buffer = messages.pop()
  for (const message of messages) {
    const response = JSON.parse(message)
    requests.get(response.id)?.(response)
    requests.delete(response.id)
  }
})

async function send(method, params, sessionId) {
  const id = ++next
  const response = await new Promise(resolve => {
    requests.set(id, resolve)
    chrome.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + '\0')
  })
  if (response.error) throw new Error(method + ' failed')
  return response.result
}

async function check(origin, password, factor) {
  const request = (method, path, options = {}) =>
    fetch('/api/v1/' + path, { method, ...options })
  if (location.origin !== origin || !isSecureContext) return 'invalid TLS origin'
  if (!performance.getEntriesByType('resource').some(e => e.name.endsWith('/rosier_web.js'))) {
    return 'bootstrap did not load the module'
  }
  await WebAssembly.compileStreaming(fetch('/rosier_web_bg.wasm'))
  const login = await request('POST', 'sessions', {
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ device_name: 'Chrome', password, factor })
  })
  if (login.status !== 201 || document.cookie.includes('rosier_session')) return 'cookie login'
  const session = await login.json()
  if ((await request('GET', 'library')).status !== 200) return 'cookie was not sent'
  if ((await request('DELETE', 'sessions/current')).status !== 401) return 'missing CSRF'
  const headers = { 'X-CSRF-Token': session.csrf_token }
  if ((await request('DELETE', 'sessions/current', { headers })).status !== 204) return 'logout'
  if ((await request('GET', 'library')).status !== 401) return 'session still valid'
  return 'ok'
}

const timer = setTimeout(() => chrome.kill(), 30000)
try {
  const { targetId } = await send('Target.createTarget', { url: 'about:blank' })
  const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true })
  const origin = process.env.TEST_ORIGIN
  const nav = await send('Page.navigate', { url: origin }, sessionId)
  if (nav.errorText) throw new Error(nav.errorText)
  for (let i = 0; i < 100; ++i) {
    await delay(100)
    const { result } = await send('Runtime.evaluate', {
      expression: 'document.readyState === "complete" && location.protocol === "https:"'
    }, sessionId)
    if (result.value) break
  }
  const args = JSON.stringify([origin, process.env.TEST_PASSWORD, process.env.TEST_FACTOR])
  const expression = '(' + check.toString() + ')(...' + args + ')'
  const { result } = await send('Runtime.evaluate', { expression, awaitPromise: true }, sessionId)
  if (result.value !== 'ok') throw new Error(result.value || 'browser evaluation failed')
} finally {
  clearTimeout(timer)
  if (chrome.exitCode == null && chrome.kill()) await once(chrome, 'exit')
}
