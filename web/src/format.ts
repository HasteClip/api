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

/** What a yearly price comes to a month: `$4.17`. */
export function perMonth(yearCents: number) {
  return dollars(Math.round(yearCents / 12))
}
