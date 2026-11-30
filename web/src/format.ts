// Money, sizes and dates, as the pages say them.

/** `$5`, `$50`, `$4.17`. */
export function dollars(cents: number) {
  return cents % 100 === 0 ? `$${cents / 100}` : `$${(cents / 100).toFixed(2)}`
}

/** `500 GB`, `1 TB`. */
export function storage(bytes: number) {
  const tb = 1e12
  return bytes >= tb && bytes % tb === 0 ? `${bytes / tb} TB` : `${Math.floor(bytes / 1e9)} GB`
}

/** `30 November 2027`. */
export function date(iso: string | Date) {
  return new Date(iso).toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' })
}

/** `today`, `yesterday`, `5 days ago`, or `on 4 March 2026`. */
export function ago(iso: string, now = new Date()) {
  const day = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())
  const days = Math.round((day(now) - day(new Date(iso))) / 86_400_000)
  if (days <= 0) return 'today'
  if (days === 1) return 'yesterday'
  if (days <= 30) return `${days} days ago`
  return `on ${date(iso)}`
}

/** How often a plan's billed: `monthly`, `yearly`. */
export function billed(interval: string) {
  return interval === 'year' ? 'yearly' : 'monthly'
}

/** What a yearly price comes to a month: `$4.17`. */
export function perMonth(yearCents: number) {
  return dollars(Math.round(yearCents / 12))
}

/** `0:32`, `1:05`, `1:02:05`. */
export function length(ms: number) {
  const s = Math.round(Math.max(ms, 0) / 1000)
  const h = Math.floor(s / 3600)
  const m = Math.floor(s / 60) % 60
  const pad = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`
}

/** Bytes as people read them, as storage is sold (decimal): `640 MB`,
 *  `1.2 GB`, `500 GB`, `1 TB`. */
export function bytes(n: number) {
  const units: [number, string][] = [
    [1e12, 'TB'],
    [1e9, 'GB'],
    [1e6, 'MB'],
    [1e3, 'KB'],
  ]
  for (const [size, unit] of units) {
    if (n >= size) {
      const v = n / size
      return `${v >= 100 || Number.isInteger(v) ? Math.round(v) : v.toFixed(1)} ${unit}`
    }
  }
  return `${n} bytes`
}

/** A day's heading, as the app's library has them: `Today`, `Yesterday`,
 *  `Monday 28 November` (and the year, if it isn't this one). */
export function dayHeading(d: Date, now = new Date()) {
  const day = (x: Date) => Date.UTC(x.getFullYear(), x.getMonth(), x.getDate())
  const days = Math.round((day(now) - day(d)) / 86_400_000)
  if (days === 0) return 'Today'
  if (days === 1) return 'Yesterday'
  const opts: Intl.DateTimeFormatOptions = { weekday: 'long', day: 'numeric', month: 'long' }
  if (d.getFullYear() !== now.getFullYear()) opts.year = 'numeric'
  return d.toLocaleDateString('en-GB', opts).replace(',', '')
}

/** The local day of a time, as a key: `2026-11-30`. */
export function dayKey(d: Date) {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}
