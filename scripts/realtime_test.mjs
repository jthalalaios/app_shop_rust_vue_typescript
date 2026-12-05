#!/usr/bin/env node
// End-to-end checks of the realtime and multi-currency features against a running stack.
// Node >= 22 (built-in fetch and WebSocket), no dependencies.
//
//   SEED_DEMO_PASSWORD=... node scripts/realtime_test.mjs              # http://localhost:8080
//   BASE_URL=http://127.0.0.1:18080 SEED_DEMO_PASSWORD=... node scripts/realtime_test.mjs
//
// Needs the demo seed (admin@, operator@, user@shop.test). Creates throwaway users, products,
// orders and conversations; safe to run repeatedly (it registers 2 users per run: the API
// allows 10 registrations per IP and hour). The currency checkout check runs when a
// non-base currency is available (an EXCHANGE_RATE_API_KEY is configured).
// Registrations are verified through the emailed link, read from Mailpit (MAILPIT_URL,
// default http://localhost:8025).

import { randomUUID } from 'node:crypto'
import { readFileSync } from 'node:fs'

const BASE = (process.env.BASE_URL ?? 'http://localhost:8080').replace(/\/$/, '')
const API = `${BASE}/api/v1`
const WS = `${BASE.replace(/^http/, 'ws')}/api/v1/ws`
const MAILPIT = (process.env.MAILPIT_URL ?? 'http://localhost:8025').replace(/\/$/, '')

function demoPassword() {
  if (process.env.SEED_DEMO_PASSWORD) return process.env.SEED_DEMO_PASSWORD
  try {
    const line = readFileSync(new URL('../.env', import.meta.url), 'utf8')
      .split('\n')
      .find((l) => l.startsWith('SEED_DEMO_PASSWORD='))
    if (line) return line.split('=', 2)[1].trim().replace(/^['"]|['"]$/g, '')
  } catch {
    /* fall through */
  }
  console.error('SEED_DEMO_PASSWORD not set')
  process.exit(2)
}

const PASSWORD = demoPassword()
const failures = []

function check(name, condition, detail) {
  console.log(`  ${condition ? 'ok  ' : 'FAIL'} ${name}${!condition && detail !== undefined ? `  (${JSON.stringify(detail)})` : ''}`)
  if (!condition) failures.push(name)
}

async function call(method, path, { body, token, lang = 'en', headers = {} } = {}) {
  for (;;) {
    const res = await fetch(`${API}${path}`, {
      method,
      headers: {
        Accept: 'application/json',
        'Accept-Language': lang,
        ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}),
        ...(token ? { Authorization: `Bearer ${token}` } : {}),
        ...headers,
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      redirect: 'manual',
    })
    // A polite client waits out short throttling (not the API's own 429s under test, and not
    // long windows such as the hourly registration limit: those are reported instead)
    const wait = Number(res.headers.get('Retry-After')) || 1
    if (res.status === 429 && wait <= 30 && !path.startsWith('/chat') && !path.startsWith('/auth/login')) {
      await sleep(wait * 1000)
      continue
    }
    const text = await res.text()
    let data = null
    try {
      data = text ? JSON.parse(text) : null
    } catch {
      data = text
    }
    return { status: res.status, data, headers: res.headers }
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function login(email) {
  const r = await call('POST', '/auth/login', { body: { email, password: PASSWORD } })
  if (r.status !== 200) throw new Error(`login ${email}: ${r.status} ${JSON.stringify(r.data)}`)
  return { token: r.data.token, user: r.data.user }
}

/** The verification link's token from the newest email to `address` (Mailpit API) */
async function verificationToken(address, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs
  const query = encodeURIComponent(`to:"${address}"`)
  while (Date.now() < deadline) {
    const found = await (await fetch(`${MAILPIT}/api/v1/search?query=${query}&limit=1`)).json()
    if (found.messages?.length) {
      const message = await (await fetch(`${MAILPIT}/api/v1/message/${found.messages[0].ID}`)).json()
      const match = /\/verify-email\?token=([A-Za-z0-9_-]+)/.exec(message.Text)
      if (!match) throw new Error(`no verification link in the email to ${address}`)
      return match[1]
    }
    await sleep(500)
  }
  throw new Error(`no email to ${address} within ${timeoutMs / 1000}s (is Mailpit at ${MAILPIT}?)`)
}

/** Registers, follows the emailed verification link, then signs in */
async function register(prefix) {
  const email = `${prefix}-${randomUUID().slice(0, 8)}@shop.test`
  const r = await call('POST', '/auth/register', { body: { name: `${prefix} tester`, email, password: PASSWORD } })
  if (r.status !== 201) throw new Error(`register: ${r.status} ${JSON.stringify(r.data)}`)
  const v = await call('POST', '/auth/email/verify', { body: { token: await verificationToken(email) } })
  if (v.status !== 200) throw new Error(`verify ${email}: ${v.status} ${JSON.stringify(v.data)}`)
  return login(email)
}

/**
 * A WebSocket client with a frame inbox, ref-based requests and close tracking. A refused
 * handshake (the gateway's per-IP burst limit right after the parallel checkout tests) is
 * retried with a fresh ticket, like the SPA's reconnect.
 */
async function connect(token, lang = 'en') {
  for (let attempt = 1; ; attempt++) {
    try {
      return await connectOnce(token, lang)
    } catch (err) {
      if (attempt >= 4) throw err
      await sleep(1000 * attempt)
    }
  }
}

async function connectOnce(token, lang) {
  const t = await call('POST', '/realtime/ticket', { token })
  if (t.status !== 200) throw new Error(`ticket: ${t.status}`)
  const ws = new WebSocket(`${WS}?ticket=${encodeURIComponent(t.data.ticket)}&lang=${lang}`)
  const inbox = []
  const waiters = []
  let closed = null
  let seq = 0
  ws.onmessage = (e) => {
    const frame = JSON.parse(e.data)
    inbox.push(frame)
    for (const w of [...waiters]) if (w.match(frame)) w.resolve(frame)
  }
  ws.onclose = (e) => {
    closed = { code: e.code, reason: e.reason }
    for (const w of [...waiters]) w.onClose?.(closed)
  }

  function waitFor(match, ms = 5000) {
    const found = inbox.find(match)
    if (found) return Promise.resolve(found)
    return new Promise((resolve, reject) => {
      const w = {
        match,
        resolve: (f) => {
          clearTimeout(timer)
          waiters.splice(waiters.indexOf(w), 1)
          resolve(f)
        },
      }
      const timer = setTimeout(() => {
        waiters.splice(waiters.indexOf(w), 1)
        reject(new Error('timeout'))
      }, ms)
      waiters.push(w)
    })
  }

  const client = {
    ws,
    inbox,
    get closed() {
      return closed
    },
    waitFor,
    /** Waits for an event type, optionally with a predicate on its data */
    event: (type, pred = () => true, ms) => waitFor((f) => f.type === type && pred(f.data), ms),
    async request(frame) {
      const ref = `t${++seq}`
      ws.send(JSON.stringify({ ...frame, ref }))
      return waitFor((f) => f.ref === ref && (f.type === 'ack' || f.type === 'error' || f.type === 'pong'))
    },
    waitClose(ms = 5000) {
      if (closed) return Promise.resolve(closed)
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('no close')), ms)
        waiters.push({ match: () => false, onClose: (c) => (clearTimeout(timer), resolve(c)) })
      })
    },
    close: () => ws.close(1000),
  }
  const hello = waitFor((f) => f.type === 'hello')
  hello.catch(() => {})
  const refused = new Promise((_, reject) => {
    ws.addEventListener('close', (e) => reject(new Error(`closed before hello (${e.code})`)))
  })
  refused.catch(() => {})
  client.hello = await Promise.race([hello, refused])
  return client
}

const settle = (p) => p.then((v) => v, (e) => ({ error: e.message }))

async function main() {
  console.log('setup')
  const admin = await login('admin@shop.test')
  const operator = await login('operator@shop.test')
  const demoUser = await login('user@shop.test')
  const alice = await register('alice')
  const bob = await register('bob')
  check('fresh users registered', alice.user.role === 'user' && bob.user.role === 'user')

  console.log('i18n')
  {
    const el = await call('GET', '/products/999999999', { lang: 'el' })
    const en = await call('GET', '/products/999999999', { lang: 'en' })
    check('404 message in Greek', el.status === 404 && /[α-ωΑ-Ω]/.test(el.data.message), el.data)
    check('404 message in English', en.status === 404 && /not found/i.test(en.data.message), en.data)
    check('stable error code regardless of language', el.data.code === en.data.code && !!el.data.code)
    const v = await call('POST', '/auth/register', { lang: 'el', body: { name: 'x', email: 'nope', password: 'short' } })
    check('validation errors localised per field', v.status === 422 && /[α-ωΑ-Ω]/.test(v.data.errors?.email?.[0] ?? ''), v.data)
    check('validation code', v.data.code === 'validation.failed', v.data.code)
    const pref = await call('PATCH', '/auth/preferences', { token: alice.token, body: { locale: 'el' } })
    check('locale preference saved', pref.status === 200 && pref.data.locale === 'el', pref.data)
    const bad = await call('PATCH', '/auth/preferences', { token: alice.token, body: { currency: 'XXX' } })
    check('unknown currency refused', bad.status === 422 && !!bad.data.errors?.currency, bad.data)
    await call('PATCH', '/auth/preferences', { token: alice.token, body: { locale: 'en' } })
  }

  console.log('meta & currencies')
  const meta = await call('GET', '/meta')
  check('meta', meta.status === 200 && meta.data.base_currency === 'EUR' && meta.data.locales.includes('el'), meta.data)
  const currencies = (await call('GET', '/currencies')).data
  check('base currency listed first', currencies[0]?.code === 'EUR' && currencies[0].is_base)
  check('only available currencies listed', currencies.every((c) => c.available && c.rate))
  {
    const r = await call('GET', '/admin/currencies', { token: operator.token })
    check('operator cannot manage currencies', r.status === 403, r.status)
    const all = await call('GET', '/admin/currencies', { token: admin.token })
    check('admin lists all currencies', all.status === 200 && all.data.length >= 10, all.status)
    const base = await call('PATCH', '/admin/currencies/EUR', { token: admin.token, body: { is_active: false } })
    check('base currency cannot be disabled', base.status === 409, base.data)
  }

  console.log('checkout: locking and currency')
  const category = (await call('GET', '/categories')).data[0]
  const created = await call('POST', '/admin/products', {
    token: operator.token,
    body: { category_id: category.id, name: `Race ${randomUUID().slice(0, 6)}`, description: 'e2e', price_cents: 1999, stock: 3, is_active: true },
  })
  check('product created with version 1', created.status === 201 && created.data.version === 1, created.data)
  const product = created.data
  {
    const buyers = [alice, bob, demoUser]
    const order = (b) =>
      call('POST', '/orders', {
        token: b.token,
        headers: { 'Idempotency-Key': randomUUID().replace(/-/g, '') },
        body: {
          items: [{ product_id: product.id, quantity: 1 }],
          shipping_name: 'Race Tester',
          shipping_address: '1 Concurrency Street',
          shipping_city: 'Athens',
          shipping_postal_code: '10557',
          notes: null,
        },
      })
    const results = await Promise.all([...buyers, ...buyers].map(order))
    const ok = results.filter((r) => r.status === 201).length
    const refused = results.filter((r) => r.status === 409 || r.status === 422)
    check('6 concurrent buyers, stock 3: exactly 3 orders', ok === 3, results.map((r) => r.status))
    check('the others get a clear refusal (no 500)', refused.length === 3 && refused.every((r) => r.data?.message), refused.map((r) => r.data))
    const after = await call('GET', `/admin/products/${product.id}`, { token: operator.token })
    check('stock is exactly 0, never negative', after.data.stock === 0, after.data.stock)
    check('every sale bumped the version', after.data.version === 4, after.data.version)

    const stale = await call('PUT', `/admin/products/${product.id}`, {
      token: operator.token,
      body: { category_id: category.id, name: product.name, description: 'stale edit', price_cents: 1, stock: 100, is_active: true, version: 1 },
    })
    check('edit from a stale form refused (optimistic lock)', stale.status === 409 && stale.data.code === 'products.stale', stale.data)
    const fresh = await call('PUT', `/admin/products/${product.id}`, {
      token: operator.token,
      body: { category_id: category.id, name: product.name, description: 'fresh edit', price_cents: 1999, stock: 10, is_active: true, version: after.data.version },
    })
    check('edit from the current version accepted', fresh.status === 200 && fresh.data.version === after.data.version + 1, fresh.data)
  }

  const foreign = currencies.find((c) => !c.is_base)
  if (foreign) {
    const r = await call('POST', '/orders', {
      token: alice.token,
      headers: { 'Idempotency-Key': randomUUID().replace(/-/g, '') },
      body: {
        items: [{ product_id: product.id, quantity: 3 }],
        shipping_name: 'Alice Tester',
        shipping_address: '1 Currency Road',
        shipping_city: 'Athens',
        shipping_postal_code: '10557',
        notes: null,
        currency: foreign.code,
      },
    })
    // Same formula as the API (and the SPA): unit converted and rounded, then multiplied
    const [whole, frac = ''] = foreign.rate.split('.')
    const num = 1999n * BigInt(whole + frac) * 10n ** BigInt(Math.max(foreign.minor_unit - 2, 0))
    const den = 10n ** BigInt(frac.length) * 10n ** BigInt(Math.max(2 - foreign.minor_unit, 0))
    const unit = Number((2n * num + den) / (2n * den))
    check(`checkout in ${foreign.code}`, r.status === 201 && r.data.currency === foreign.code, r.data)
    check('rate locked in on the order', r.data.exchange_rate === foreign.rate, [r.data.exchange_rate, foreign.rate])
    check('charged total = converted unit price x qty', r.data.currency_total_minor === unit * 3, [r.data.currency_total_minor, unit * 3])
    check('base total kept for accounting', r.data.total_cents === 1999 * 3, r.data.total_cents)
    const wrong = await call('POST', '/orders', {
      token: alice.token,
      headers: { 'Idempotency-Key': randomUUID().replace(/-/g, '') },
      body: { items: [{ product_id: product.id, quantity: 1 }], shipping_name: 'Alice Tester', shipping_address: '1 Currency Road', shipping_city: 'Athens', shipping_postal_code: '10557', notes: null, currency: 'ZZZ' },
    })
    check('unavailable currency refused at checkout', wrong.status === 422 && !!wrong.data.errors?.currency, wrong.data)
  } else {
    console.log('  skip foreign-currency checkout (no exchange rates configured)')
  }

  console.log('websocket')
  const aliceWs = await connect(alice.token)
  const bobWs = await connect(bob.token, 'el')
  const opWs = await connect(operator.token)
  const adminWs = await connect(admin.token)
  check('hello frame with permissions and cooldown', aliceWs.hello.data.user.id === alice.user.id && aliceWs.hello.data.chat_cooldown_seconds > 0)
  {
    const t = await call('POST', '/realtime/ticket', { token: alice.token })
    const once = new WebSocket(`${WS}?ticket=${t.data.ticket}`)
    await new Promise((r) => (once.onopen = once.onerror = r))
    once.close()
    const again = new WebSocket(`${WS}?ticket=${t.data.ticket}`)
    const outcome = await new Promise((r) => {
      again.onopen = () => r('open')
      again.onerror = () => r('refused')
    })
    check('tickets are single use', outcome === 'refused', outcome)
    const noTicket = await new Promise((r) => {
      const s = new WebSocket(`${WS}?ticket=${'x'.repeat(43)}`)
      s.onopen = () => r('open')
      s.onerror = () => r('refused')
    })
    check('invalid ticket refused', noTicket === 'refused', noTicket)
  }
  {
    const pong = await aliceWs.request({ type: 'ping' })
    check('ping/pong', pong.type === 'pong')
    // Unparseable frames carry no usable ref: the error comes back with ref null
    bobWs.ws.send(JSON.stringify({ type: 'nope', ref: 'x1' }))
    const junk = await settle(bobWs.waitFor((f) => f.type === 'error' && f.ref === null))
    check('unknown frame answered with a localised error', junk.status === 400 && /[α-ωΑ-Ω]/.test(junk.error?.message ?? ''), junk)
  }

  console.log('global chat')
  {
    const body = `hello ${randomUUID().slice(0, 6)}`
    const ack = await aliceWs.request({ type: 'chat.send', body })
    check('message acknowledged', ack.type === 'ack' && ack.data.body === body, ack)
    const seen = await settle(bobWs.event('chat.message', (d) => d.body === body))
    check('broadcast to other users live', !seen.error, seen)
    const again = await aliceWs.request({ type: 'chat.send', body: 'too soon' })
    check('10s cooldown enforced', again.type === 'error' && again.status === 429 && again.error.retry_after > 0 && again.error.retry_after <= 10, again)
    check('cooldown error code', again.error?.code === 'chat.cooldown', again.error?.code)
    const empty = await bobWs.request({ type: 'chat.send', body: '   ' })
    check('empty message refused with Greek message', empty.type === 'error' && empty.status === 422 && /[α-ωΑ-Ω]/.test(empty.error.message), empty)
    const history = await call('GET', '/chat/messages?limit=5', { token: bob.token })
    check('history includes the message', history.status === 200 && history.data.data.some((m) => m.body === body), history.status)
    check('history reports own status', history.data.me?.muted === false && history.data.me.can_moderate === false)
  }

  console.log('moderation')
  {
    const r1 = await call('POST', '/chat/mutes', { token: bob.token, body: { user_id: alice.user.id, minutes: 5 } })
    check('customers cannot mute', r1.status === 403, r1.status)
    const r2 = await call('POST', '/chat/mutes', { token: operator.token, body: { user_id: alice.user.id, minutes: 5, reason: 'e2e' } })
    check('operator mutes a customer', r2.status === 201 && !!r2.data.expires_at, r2.data)
    const notice = await settle(aliceWs.event('chat.muted'))
    check('muted user notified live', !notice.error && notice.data?.reason === 'e2e', notice)
    const blocked = await aliceWs.request({ type: 'chat.send', body: 'can I talk?' })
    check('muted user cannot post', blocked.type === 'error' && blocked.status === 403, blocked)
    const r3 = await call('POST', '/chat/mutes', { token: operator.token, body: { user_id: admin.user.id, minutes: 5 } })
    check('operator cannot mute an administrator', r3.status === 403, r3.status)
    const r4 = await call('POST', '/chat/mutes', { token: operator.token, body: { user_id: operator.user.id } })
    check('nobody mutes themselves', r4.status === 403, r4.status)
    const r5 = await call('POST', '/chat/mutes', { token: admin.token, body: { user_id: operator.user.id, minutes: 1 } })
    check('admin mutes an operator', r5.status === 201, r5.status)
    const list = await call('GET', '/chat/mutes', { token: operator.token })
    check('mute list for moderators', list.status === 200 && list.data.some((m) => m.user_id === alice.user.id), list.status)
    const r6 = await call('DELETE', `/chat/mutes/${operator.user.id}`, { token: operator.token })
    check('operator cannot unmute themselves', r6.status === 403, r6.status)
    const r7 = await call('DELETE', `/chat/mutes/${operator.user.id}`, { token: admin.token })
    check('admin unmutes the operator', r7.status === 204, r7.status)

    // Another administrator: admins cannot mute admins
    const promoted = await call('PATCH', `/admin/users/${bob.user.id}`, { token: admin.token, body: { role: 'admin' } })
    check('second admin for the test', promoted.status === 200, promoted.status)
    const changed = await settle(bobWs.waitClose())
    check('role change closes the socket (4002, reconnect for new permissions)', changed.code === 4002, changed)
    const r8 = await call('POST', '/chat/mutes', { token: admin.token, body: { user_id: bob.user.id, minutes: 5 } })
    check('admin cannot mute another administrator', r8.status === 403, r8.status)
    await call('PATCH', `/admin/users/${bob.user.id}`, { token: admin.token, body: { role: 'user' } })

    const r9 = await call('DELETE', `/chat/mutes/${alice.user.id}`, { token: operator.token })
    check('operator unmutes the customer', r9.status === 204, r9.status)
    const unmuted = await settle(aliceWs.event('chat.unmuted'))
    check('unmuted user notified live', !unmuted.error, unmuted)
  }

  console.log('support')
  {
    const placed = await call('POST', '/orders', {
      token: alice.token,
      headers: { 'Idempotency-Key': randomUUID().replace(/-/g, '') },
      body: { items: [{ product_id: product.id, quantity: 1 }], shipping_name: 'Alice Tester', shipping_address: '1 Support Lane', shipping_city: 'Athens', shipping_postal_code: '10557', notes: null },
    })
    const orderId = placed.data.id
    const bobAgain = await login(bob.user.email)
    const foreignOrder = await call('POST', '/support/conversations', { token: bobAgain.token, body: { order_id: orderId, message: 'not mine' } })
    check("cannot open support on someone else's order", foreignOrder.status === 422 && !!foreignOrder.data.errors?.order_id, foreignOrder.data)

    const opened = await call('POST', '/support/conversations', { token: alice.token, body: { order_id: orderId, message: 'Where is my parcel?' } })
    check('customer opens a conversation', opened.status === 201 && opened.data.status === 'waiting', opened.data)
    const conv = opened.data
    const requested = await settle(opWs.event('support.requested', (d) => d.id === conv.id))
    const requestedAdmin = await settle(adminWs.event('support.requested', (d) => d.id === conv.id))
    check('operators notified live', !requested.error && !requestedAdmin.error)
    const again = await call('POST', '/support/conversations', { token: alice.token, body: { order_id: orderId, message: 'hello?' } })
    check('one open conversation per order (continues it)', again.status === 200 && again.data.id === conv.id, again.status)
    const queue = await call('GET', '/support/conversations?scope=queue', { token: operator.token })
    check('waiting queue lists it', queue.data.data.some((c) => c.id === conv.id))
    const customerAccept = await call('POST', `/support/conversations/${conv.id}/accept`, { token: alice.token })
    check('customers cannot accept', customerAccept.status === 403, customerAccept.status)

    const join = await aliceWs.request({ type: 'support.join', conversation_id: conv.id })
    check('customer joins the conversation topic', join.type === 'ack', join)
    const [a, b] = await Promise.all([
      call('POST', `/support/conversations/${conv.id}/accept`, { token: operator.token }),
      call('POST', `/support/conversations/${conv.id}/accept`, { token: admin.token }),
    ])
    const statuses = [a.status, b.status].sort()
    check('concurrent accepts: exactly one wins', statuses[0] === 200 && statuses[1] === 409, statuses)
    const winner = a.status === 200 ? { auth: operator, ws: opWs } : { auth: admin, ws: adminWs }
    const loser = a.status === 200 ? { auth: admin, ws: adminWs } : { auth: operator, ws: opWs }
    const accepted = await settle(aliceWs.event('support.accepted', (d) => d.id === conv.id))
    check('customer notified of the operator joining', accepted.data?.operator_id === winner.auth.user.id, accepted)

    await winner.ws.request({ type: 'support.join', conversation_id: conv.id })
    const sent = await winner.ws.request({ type: 'support.send', conversation_id: conv.id, body: 'Hi Alice, checking now.' })
    check('operator writes over the websocket', sent.type === 'ack', sent)
    const got = await settle(aliceWs.event('support.message', (d) => d.body === 'Hi Alice, checking now.'))
    check('customer receives it live', !got.error, got)
    const reply = await aliceWs.request({ type: 'support.send', conversation_id: conv.id, body: 'Thanks!' })
    check('customer replies', reply.type === 'ack', reply)
    const gotReply = await settle(winner.ws.event('support.message', (d) => d.body === 'Thanks!'))
    check('operator receives the reply live', !gotReply.error, gotReply)
    const intruder = await loser.ws.request({ type: 'support.send', conversation_id: conv.id, body: 'me too' })
    check('other staff cannot write in an accepted conversation', intruder.type === 'error' && intruder.status === 403, intruder)
    const outsider = await call('GET', `/support/conversations/${conv.id}`, { token: bobAgain.token })
    check("other customers cannot read it (404)", outsider.status === 404, outsider.status)

    const closed = await call('POST', `/support/conversations/${conv.id}/close`, { token: alice.token })
    check('customer closes it', closed.status === 200 && closed.data.status === 'closed', closed.data)
    const closedEvt = await settle(winner.ws.event('support.closed', (d) => d.id === conv.id))
    check('operator notified of the close', !closedEvt.error)
    const late = await aliceWs.request({ type: 'support.send', conversation_id: conv.id, body: 'one more thing' })
    check('no messages after closing', late.type === 'error' && late.status === 409, late)
    const reopened = await call('POST', '/support/conversations', { token: alice.token, body: { order_id: orderId, message: 'New question' } })
    check('a closed conversation lets a new one open', reopened.status === 201 && reopened.data.id !== conv.id, reopened.status)
  }

  console.log('session revocation')
  {
    const r = await call('POST', '/auth/logout-all', { token: alice.token })
    check('logout everywhere', r.status === 204, r.status)
    const c = await settle(aliceWs.waitClose())
    check('open socket closed with 4001 (session ended)', c.code === 4001, c)
  }

  for (const s of [opWs, adminWs]) s.close()
  await call('DELETE', `/admin/products/${product.id}`, { token: operator.token })

  console.log()
  if (failures.length) {
    console.log(`${failures.length} check(s) failed:\n  - ${failures.join('\n  - ')}`)
    process.exit(1)
  }
  console.log('all checks passed')
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
