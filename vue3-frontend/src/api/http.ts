// The single HTTP client: bearer token, JSON, timeouts, cancellation and the API's error shape
// ({ message, errors: { field: [..] } }) turned into a typed ApiError.

const BASE_URL = (import.meta.env.VITE_API_BASE_URL ?? '/api/v1').replace(/\/$/, '')
const TIMEOUT_MS = 15_000

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly errors: Record<string, string[]> = {},
    readonly retryAfter: number | null = null,
  ) {
    super(message)
    this.name = 'ApiError'
  }

  /** First message for a field, e.g. err.field('email') */
  field(name: string): string | undefined {
    return this.errors[name]?.[0]
  }

  get isValidation(): boolean {
    return this.status === 422
  }
}

type TokenProvider = () => string | null
type UnauthorizedHandler = () => void

let tokenProvider: TokenProvider = () => null
let onUnauthorized: UnauthorizedHandler = () => {}

/** Wired by the auth store (avoids an import cycle between store and client) */
export function configureHttp(provider: TokenProvider, unauthorized: UnauthorizedHandler): void {
  tokenProvider = provider
  onUnauthorized = unauthorized
}

export type Query = Record<string, string | number | boolean | null | undefined>

function buildUrl(path: string, query?: Query): string {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(query ?? {})) {
    // The API rejects unknown or empty parameters: send only meaningful ones
    if (value === undefined || value === null || value === '') continue
    params.set(key, String(value))
  }
  const qs = params.toString()
  return `${BASE_URL}${path}${qs ? `?${qs}` : ''}`
}

interface RequestOptions {
  query?: Query
  body?: unknown
  headers?: Record<string, string>
  signal?: AbortSignal
}

async function request<T>(method: string, path: string, options: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json', ...options.headers }
  const token = tokenProvider()
  if (token) headers.Authorization = `Bearer ${token}`
  if (options.body !== undefined) headers['Content-Type'] = 'application/json'

  // Abort on timeout, or when the caller cancels (e.g. a newer search superseded this one)
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(new DOMException('Request timed out', 'TimeoutError')), TIMEOUT_MS)
  const forwardAbort = () => controller.abort(options.signal?.reason)
  options.signal?.addEventListener('abort', forwardAbort, { once: true })

  let response: Response
  try {
    response = await fetch(buildUrl(path, options.query), {
      method,
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: controller.signal,
      // Bearer auth only: never send cookies, never follow redirects to other origins blindly
      credentials: 'omit',
      cache: 'no-store',
    })
  } catch (err) {
    if (options.signal?.aborted) throw err // caller cancelled: let them ignore it
    const timedOut = err instanceof DOMException && err.name === 'TimeoutError'
    throw new ApiError(0, timedOut ? 'The server took too long to respond.' : 'Network error. Check your connection.')
  } finally {
    clearTimeout(timer)
    options.signal?.removeEventListener('abort', forwardAbort)
  }

  if (response.status === 204) return undefined as T

  const text = await response.text()
  let payload: unknown = null
  if (text) {
    try {
      payload = JSON.parse(text)
    } catch {
      payload = null
    }
  }

  if (!response.ok) {
    const body = (payload ?? {}) as { message?: string; errors?: Record<string, string[]> }
    const retryAfter = Number(response.headers.get('Retry-After')) || null
    if (response.status === 401 && token) onUnauthorized()
    throw new ApiError(response.status, body.message ?? defaultMessage(response.status), body.errors ?? {}, retryAfter)
  }
  return payload as T
}

function defaultMessage(status: number): string {
  if (status === 429) return 'Too many requests. Please slow down.'
  if (status >= 500) return 'Something went wrong on our side. Please retry.'
  return 'Request failed.'
}

export const http = {
  get: <T>(path: string, query?: Query, signal?: AbortSignal) => request<T>('GET', path, { query, signal }),
  post: <T>(path: string, body?: unknown, headers?: Record<string, string>) => request<T>('POST', path, { body, headers }),
  put: <T>(path: string, body?: unknown) => request<T>('PUT', path, { body }),
  patch: <T>(path: string, body?: unknown) => request<T>('PATCH', path, { body }),
  delete: <T>(path: string) => request<T>('DELETE', path),
}

export function isAbort(err: unknown): boolean {
  return err instanceof DOMException && err.name === 'AbortError'
}
