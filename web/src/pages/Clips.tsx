// Your clips: the ones kept in the cloud, by day as in the app's library,
// with how much room they take. Opening one plays it.

import { useEffect, useState } from 'react'
import { ApiError, clipUrl, get, getAccount, type CloudClip, type Storage } from '../api'
import { bytes, date, dayHeading, dayKey, length } from '../format'
import { Link, navigate, query, useLocation } from '../router'
import { ErrorText, Loading, Nav, Notice, Page } from '../ui'

/** Clips by the day they were recorded, the newest first. */
export function byDay(clips: CloudClip[], now = new Date()) {
  const days = new Map<string, { heading: string; clips: CloudClip[] }>()
  for (const c of clips) {
    const d = new Date(c.recorded_at ?? 0)
    const key = dayKey(d)
    if (!days.has(key)) days.set(key, { heading: dayHeading(d, now), clips: [] })
    days.get(key)!.clips.push(c)
  }
  return [...days.values()]
}

export function Thumb({ clip }: { clip: CloudClip }) {
  return (
    <div className="thumb" style={{ aspectRatio: `${clip.width} / ${clip.height}` }}>
      {clip.has_thumb && <img src={clipUrl(clip.id, 'thumb')} alt="" loading="lazy" />}
      <span className="length">{length(clip.duration_ms)}</span>
    </div>
  )
}

export function Clips() {
  const { query: q } = useLocation()
  const [storage, setStorage] = useState<Storage | null>(null)
  const [clips, setClips] = useState<CloudClip[] | null>(null)
  const [error, setError] = useState('')

  useEffect(() => {
    ;(async () => {
      try {
        if (!(await getAccount())) return navigate(`/login${query({ next: '/' })}`, { replace: true })
        const [s, c] = await Promise.all([get<Storage>('/api/cloud'), get<CloudClip[]>('/api/cloud/clips')])
        setStorage(s)
        setClips(c)
      } catch (e) {
        if (e instanceof ApiError && e.status === 404) setError('cloud-missing')
        else setError(e instanceof Error ? e.message : String(e))
      }
    })()
  }, [])

  if (error === 'cloud-missing') return <Notice title="Your clips" text="Cloud storage isn’t here yet." />
  if (!storage || !clips)
    return error ? (
      <Page title="Your clips" bar={<Nav />}>
        <ErrorText>{error}</ErrorText>
      </Page>
    ) : (
      <Loading />
    )

  const live = clips.filter((c) => !c.deleted_at)
  const deleted = clips.length - live.length
  const ended = !storage.writable && storage.kept_until
  const neverHad = !storage.writable && !storage.kept_until && clips.length === 0

  return (
    <Page title="Your clips" bar={<Nav />}>
      <div className="library">
        <div className="library-head">
          <h1>Your clips</h1>
          {storage.writable && (
            <div className="meter" aria-label="Cloud storage">
              <p>
                {bytes(storage.used)} of {bytes(storage.quota)} used
              </p>
              <div className="meter-bar">
                <span style={{ width: `${Math.min(100, (storage.used / Math.max(storage.quota, 1)) * 100)}%` }} />
              </div>
            </div>
          )}
        </div>
        {q.has('deleted') && (
          <p className="ok" role="status">
            Moved to Recently deleted. It goes for good in 30 days, unless you restore it.
          </p>
        )}

        {neverHad && (
          <section className="empty">
            <h2>Keep your clips in the cloud</h2>
            <p>
              With a plan, HasteClip keeps your clips online, encrypted. They free up room on your computer, come back on any computer
              you sign in on, and you can watch, download and share them here.
            </p>
            <Link className="button" href="/plans">
              See plans
            </Link>
          </section>
        )}

        {ended && (
          <section className="panel notice-panel">
            <h2>Your plan has ended</h2>
            <p>
              Your clips are kept until {date(storage.kept_until!)}. Download the ones you want, or take a plan again to keep them all.
            </p>
            <div className="row-actions">
              <Link className="button" href="/plans">
                See plans
              </Link>
            </div>
          </section>
        )}

        {storage.writable && live.length === 0 && (
          <section className="empty">
            <h2>No clips here yet</h2>
            <p>Clips upload to the cloud from the HasteClip app. Turn it on in HasteClip under Settings, Account.</p>
          </section>
        )}

        {byDay(live).map((day) => (
          <section key={day.heading} className="day">
            <h2>{day.heading}</h2>
            <ul className="grid">
              {day.clips.map((c) => (
                <li key={c.id}>
                  {c.state === 'ready' ? (
                    <Link className="tile" href={`/clips/${encodeURIComponent(c.id)}`}>
                      <Thumb clip={c} />
                      <strong>{c.title || 'Clip'}</strong>
                      {c.game && <span>{c.game}</span>}
                    </Link>
                  ) : (
                    <div className="tile uploading">
                      <Thumb clip={c} />
                      <strong>{c.title || 'Clip'}</strong>
                      <span>Uploading from HasteClip</span>
                    </div>
                  )}
                </li>
              ))}
            </ul>
          </section>
        ))}

        {deleted > 0 && (
          <p className="fine deleted-link">
            <Link href="/deleted">Recently deleted ({deleted})</Link>
          </p>
        )}
      </div>
    </Page>
  )
}
