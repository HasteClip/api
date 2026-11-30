// The server's JSON (`/api/…` on this host). What changes something goes as
// JSON, which the server takes only from this site's own pages.

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message)
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  let res: Response
  try {
    res = await fetch(path, {
      method,
      credentials: 'same-origin',
      headers: method === 'GET' ? {} : { 'Content-Type': 'application/json' },
      body: method === 'GET' ? undefined : JSON.stringify(body ?? {}),
    })
  } catch {
    throw new ApiError(0, 'HasteClip’s server can’t be reached. Check your connection.')
  }
  if (res.status === 204) return undefined as T
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new ApiError(res.status, data.error ?? 'Something went wrong on our side. Try again in a bit.')
  return data as T
}

export const get = <T>(path: string) => call<T>('GET', path)
export const post = <T>(path: string, body?: unknown) => call<T>('POST', path, body)

export type Plan = { key: string; name: string; storage: number; month: number; year: number }

export type Config = {
  providers: { key: string; name: string }[]
  plans: Plan[]
  yearly_saving: number
  buyable: boolean
}

export type Account = {
  email: string
  plan: {
    key: string
    name: string
    interval: 'month' | 'year' | string
    storage: number
    month: number
    year: number
    period_end: string | null
    cancels: boolean
    past_due: boolean
  } | null
  plan_ended_at: string | null
  manageable: boolean
  sessions: { id: number; app: boolean; name: string; last_used: string | null; current: boolean }[]
  identities: { key: string; name: string; email: string | null; can_link: boolean }[]
  links: number
}

let config: Promise<Config> | null = null

/** What the server says before anyone's signed in (asked once). */
export function getConfig() {
  config ??= get<Config>('/api/config').catch((e) => {
    config = null
    throw e
  })
  return config
}

/** The signed-in account, or `null` when signed out. */
export async function getAccount(): Promise<Account | null> {
  try {
    return await get<Account>('/api/account')
  } catch (e) {
    if (e instanceof ApiError && e.status === 401) return null
    throw e
  }
}

/** Go to where the server said: a page here, or another site (Stripe, the
 *  desktop app on this computer). */
export function go(to: string, navigate: (to: string) => void) {
  if (to.startsWith('/')) navigate(to)
  else location.assign(to)
}
