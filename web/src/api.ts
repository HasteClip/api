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
export const del = <T>(path: string) => call<T>('DELETE', path)
export const patch = <T>(path: string, body?: unknown) => call<T>('PATCH', path, body)

/** What an error says, for showing. */
export const said = (e: unknown) => (e instanceof Error ? e.message : String(e))

export type Plan = { key: string; name: string; storage: number; month: number; year: number }

export type Config = {
  providers: { key: string; name: string }[]
  plans: Plan[]
  yearly_saving: number
  buyable: boolean
  /** Days a clip stays in Recently deleted. */
  deleted_days: number
  /** Days an unwatched link stays up without a plan (`null`: for good). */
  link_days: number | null
  /** Minutes an emailed code works. */
  code_minutes: number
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
    /** A change waiting for the end of what's paid for: to this, then. */
    next: { key: string; name: string; interval: 'month' | 'year' | string; at: string } | null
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

/** The account's cloud storage. */
export type Storage = {
  /** Bytes used, and the plan's room. */
  used: number
  quota: number
  /** Whether clips can be added now (a plan it has now). */
  writable: boolean
  /** After a plan ends: when its clips go. */
  kept_until: string | null
}

/** A clip's details, as the desktop app keeps them (and sent them). Parts
 *  may be missing: older versions of the app sent less. */
export type Meta = {
  title?: string
  game?: string | null
  /** Its file's name (the app's card titles come from it). */
  file?: string
  /** Its game folder in the library; none: "Other". */
  folder?: string | null
  /** Its edit's id, when it's edited. */
  edit_id?: string | null
  moments?: {
    /** Seconds before the end of the recording, and what it was. */
    kills?: [number, string][]
    /** Seconds into the recording. */
    markers?: number[]
  }
  collections?: string[]
  original?: { file: string; size: number } | null
  /** An edited clip's parts of the recording (its seconds), and the
   *  recording's length: its moments are in the recording's time. */
  edit?: { parts: [number, number][]; recording: number } | null
}

/** A clip in the cloud, as listed: all up (the list leaves out one that's
 *  on its way, as a cloud drive does a file). */
export type CloudClip = {
  id: string
  title: string
  game: string | null
  recorded_at: string | null
  duration_ms: number
  width: number
  height: number
  fps?: number | null
  /** Its video's codec as the app named it (`h264`, `av1`): the player
   *  plays the clip itself only where the browser can. */
  codec?: string | null
  /** Bytes it counts against the storage (its original too). */
  size: number
  /** The clip itself, in bytes (with its length, its bitrate). */
  video_size?: number
  /** Of those, the recording an edited clip was cut from. */
  original_size: number
  has_original: boolean
  /** The clips it's a newer version of. */
  replaced: string[]
  /** It has a lighter version (720p, for slower connections and browsers
   *  that can't play the clip itself): `…/video` plays it, `?original=1`
   *  the clip itself. Its size, and its picture once the app says it. */
  has_web: boolean
  web_size?: number | null
  web_width?: number | null
  web_height?: number | null
  has_thumb: boolean
  /** It has a waveform for the player (`…/wave`). */
  has_wave: boolean
  /** In Recently deleted since then. */
  deleted_at: string | null
  /** In Recently deleted from everywhere, not only from the cloud (the
   *  computers that have it keep theirs then). */
  deleted_everywhere: boolean
  /** The account's computers that have it, as it is in the cloud, by name. */
  held_on: string[]
  /** Its details' version (see `ClipChange.version`). */
  meta_version: number
  link: string | null
  link_views: number | null
  meta: Meta | null
}

/** One of the account's collections in the cloud (deleted ones are listed
 *  too, so every computer that knew one learns it's gone). */
export type CloudCollection = { id: string; name: string; updated_at: string; deleted: boolean }

/** What the web changes about a clip. */
export type ClipChange = {
  title?: string
  /** Its game folder; empty: none ("Other"). */
  folder?: string
  collections?: string[]
  markers?: number[]
  /** The version of its details this was made from (`meta_version`):
   *  changed elsewhere since, the server says 409, and it's made again on
   *  the latest. */
  version?: number
}

const clipPath = (id: string) => `/api/cloud/clips/${encodeURIComponent(id)}`

export const clipUrl = (id: string, what: 'thumb' | 'video' | 'download' | 'wave', opts: { original?: boolean; recording?: boolean } = {}) =>
  `${clipPath(id)}/${what}${opts.original ? '?original=1' : opts.recording ? '?recording=1' : ''}`

export const cloud = {
  list: () => get<CloudClip[]>('/api/cloud/clips'),
  storage: () => get<Storage>('/api/cloud'),
  change: (id: string, c: ClipChange) => patch<void>(clipPath(id), c),
  remove: (id: string, now = false) => del<void>(`${clipPath(id)}${now ? '?now=1' : ''}`),
  /** Only from the cloud: the computers that have it keep it. */
  removeFromCloud: (id: string) => del<void>(`${clipPath(id)}?from=cloud`),
  /** The account's cloud change count, once it moves past `since` (the
   *  server answers as soon as it does, or after 50 s with nothing; at once
   *  with none). */
  changes: async (since: number | null, signal: AbortSignal): Promise<number> => {
    const res = await fetch(`/api/cloud/changes${since === null ? '' : `?since=${since}`}`, { credentials: 'same-origin', signal })
    if (!res.ok) throw new ApiError(res.status, 'changes')
    return ((await res.json()) as { version: number }).version
  },
  restore: (id: string) => post<void>(`${clipPath(id)}/restore`),
  share: (id: string) => post<{ id: string; url: string }>(`${clipPath(id)}/link`),
  unshare: (id: string) => del<void>(`${clipPath(id)}/link`),
  collections: () => get<CloudCollection[]>('/api/cloud/collections'),
  putCollection: (id: string, name: string) => call<void>('PUT', `/api/cloud/collections/${encodeURIComponent(id)}`, { name }),
  deleteCollection: (id: string) => del<void>(`/api/cloud/collections/${encodeURIComponent(id)}`),
}

/** A new collection's id, as the app makes them (32 hex digits). */
export const newId = () => crypto.randomUUID().replace(/-/g, '')
