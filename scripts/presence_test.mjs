#!/usr/bin/env node
// End-to-end checks of who-is-online (chat presence) and live order updates over real
// WebSockets: joins and leaves, several tabs, grouping by role, what the snapshot exposes.
//
//   node scripts/presence_test.mjs          (Node 22+; SEED_DEMO_PASSWORD from env or .env)
import { readFileSync } from 'node:fs'

const ORIGIN = (process.env.BASE_URL ?? 'http://localhost:8080').replace(/\/$/, '')
const BASE = `${ORIGIN}/api/v1`
const WS = `${ORIGIN.replace(/^http/, 'ws')}/api/v1/ws`

function demoPassword() {
  if (process.env.SEED_DEMO_PASSWORD) return process.env.SEED_DEMO_PASSWORD
  const line = readFileSync(new URL('../.env', import.meta.url), 'utf8')
    .split('\n')
    .find((l) => l.startsWith('SEED_DEMO_PASSWORD='))
  if (!line) throw new Error('SEED_DEMO_PASSWORD not set')
  return line.slice('SEED_DEMO_PASSWORD='.length).trim().replace(/^['"]|['"]$/g, '')
}
const PASSWORD = demoPassword()
const failures = []
const check = (name, ok, detail = '') => {
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${ok ? '' : `  -> ${JSON.stringify(detail)}`}`)
  if (!ok) failures.push(name)
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

async function call(method, path, token, body) {
  const res = await fetch(BASE + path, {
    method,
    headers: { Accept: 'application/json', ...(body ? { 'Content-Type': 'application/json' } : {}), ...(token ? { Authorization: `Bearer ${token}` } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  })
  const text = await res.text()
  return [res.status, text ? JSON.parse(text) : null]
}
async function login(email) {
  const [s, b] = await call('POST', '/auth/login', null, { email, password: PASSWORD })
  if (s !== 200) throw new Error(`login ${email}: ${s}`)
  return b
}
/** Opens a socket; resolves after `hello`; records every event */
async function connect(token) {
  const [, { ticket }] = await call('POST', '/realtime/ticket', token)
  const ws = new WebSocket(`${WS}?ticket=${encodeURIComponent(ticket)}`)
  const events = []
  await new Promise((resolve, reject) => {
    ws.onmessage = (m) => {
      const f = JSON.parse(m.data)
      events.push(f)
      if (f.type === 'hello') resolve()
    }
    ws.onerror = reject
  })
  return { ws, events, close: () => new Promise((r) => { ws.onclose = r; ws.close() }) }
}
const ofType = (conn, type, id) => conn.events.filter((e) => e.type === type && e.data.id === id)
const ids = (list) => list.map((u) => u.id)

const admin = await login('admin@shop.test')
const operator = await login('operator@shop.test')
const user = await login('user@shop.test')
const uid = user.user.id

let [s, snap] = await call('GET', '/chat/presence')
check('presence: signed-out is 401', s === 401, s)
;[s, snap] = await call('GET', '/chat/presence', admin.token)
const userOnlineBefore = s === 200 && [...snap.members].some((u) => u.id === uid)

const op = await connect(operator.token)
await sleep(300)
const u1 = await connect(user.token)
await sleep(500)
check('presence: operator sees the user join (role user)', ofType(op, 'presence.joined', uid).some((e) => e.data.role === 'user' && e.data.name === user.user.name), op.events.map((e) => e.type))

;[s, snap] = await call('GET', '/chat/presence', user.token)
check('presence: snapshot 200 with groups', s === 200 && Array.isArray(snap.administrators) && Array.isArray(snap.operators) && Array.isArray(snap.members) && typeof snap.total === 'number', snap)
check('presence: operator listed under operators', ids(snap.operators).includes(operator.user.id) && !ids(snap.members).includes(operator.user.id), snap)
check('presence: user listed under members', ids(snap.members).includes(uid), snap)
check('presence: only id/name/role exposed', [...snap.administrators, ...snap.operators, ...snap.members].every((u) => Object.keys(u).sort().join() === 'id,name,role'), snap.members[0])
check('presence: total counts everyone listed', snap.total >= snap.administrators.length + snap.operators.length + snap.members.length, snap.total)

// A second tab: closing one of two keeps the user online
const u2 = await connect(user.token)
await sleep(300)
await u1.close()
await sleep(700)
check('presence: closing one of two tabs is not a leave', ofType(op, 'presence.left', uid).length === 0, op.events.slice(-3))
;[s, snap] = await call('GET', '/chat/presence', operator.token)
check('presence: still listed with one tab open', ids(snap.members).includes(uid))

await u2.close()
await sleep(700)
if (!userOnlineBefore) {
  check('presence: last tab closed -> presence.left', ofType(op, 'presence.left', uid).length === 1, op.events.slice(-3))
  ;[s, snap] = await call('GET', '/chat/presence', operator.token)
  check('presence: gone from the snapshot', !ids(snap.members).includes(uid), snap.members)
} else {
  console.log('SKIP leave checks: user@shop.test is signed in elsewhere')
}

// Order changes reach the owner's open pages live
{
  const live = await connect(user.token)
  const [, products] = await call('GET', '/products?in_stock=true&per_page=1')
  const res = await fetch(`${BASE}/orders`, {
    method: 'POST',
    headers: { Accept: 'application/json', 'Content-Type': 'application/json', Authorization: `Bearer ${user.token}`, 'Idempotency-Key': `e2e-${Date.now()}` },
    body: JSON.stringify({ items: [{ product_id: products.data[0].id, quantity: 1 }], shipping_name: 'Uma User', shipping_address: '1 Test Street', shipping_city: 'Athens', shipping_postal_code: '10431' }),
  })
  const order = await res.json()
  await call('PATCH', `/admin/orders/${order.id}/status`, admin.token, { status: 'cancelled' })
  await sleep(500)
  check('order.updated: staff cancellation pushed to the owner', live.events.some((e) => e.type === 'order.updated' && e.data.order_id === order.id && e.data.status === 'cancelled'), live.events.map((e) => e.type))
  await live.close()
}

// Admin grouped separately
const ad = await connect(admin.token)
await sleep(500)
check('presence: admin join broadcast with role admin', ofType(op, 'presence.joined', admin.user.id).some((e) => e.data.role === 'admin'))
;[s, snap] = await call('GET', '/chat/presence', operator.token)
check('presence: admin listed under administrators', ids(snap.administrators).includes(admin.user.id))
await ad.close()
await op.close()

console.log('\n' + (failures.length ? `${failures.length} FAILED: ${failures}` : 'ALL PASSED'))
process.exit(failures.length ? 1 : 0)
