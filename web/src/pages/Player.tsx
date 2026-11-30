// One clip: it plays (the copy made for watching, or the clip itself with
// "Original quality"), and it can be downloaded, shared, renamed or deleted.

import { useEffect, useRef, useState, type FormEvent } from 'react'
import { clipUrl, del, get, getAccount, patch, post, type CloudClip } from '../api'
import { date, length } from '../format'
import { Link, navigate, query } from '../router'
import { ErrorText, Loading, Nav, Notice, Page } from '../ui'

export function Player({ id }: { id: string }) {
  const [clip, setClip] = useState<CloudClip | null | undefined>(undefined)
  const [original, setOriginal] = useState(false)
  const [link, setLink] = useState<string | null>(null)
  const [copied, setCopied] = useState(false)
  const [renaming, setRenaming] = useState(false)
  const [name, setName] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const video = useRef<HTMLVideoElement>(null)
  // Where the video was when the quality changed, to go on from there.
  const resume = useRef<{ time: number; playing: boolean } | null>(null)

  useEffect(() => {
    ;(async () => {
      try {
        if (!(await getAccount())) return navigate(`/login${query({ next: `/clips/${id}` })}`, { replace: true })
        const all = await get<CloudClip[]>('/api/cloud/clips')
        const c = all.find((x) => x.id === id) ?? null
        setClip(c)
        setLink(c?.link ?? null)
        setName(c?.title ?? '')
      } catch (e) {
        setError(e instanceof Error ? e.message : String(e))
        setClip(null)
      }
    })()
  }, [id])

  const switchQuality = () => {
    const v = video.current
    if (v) resume.current = { time: v.currentTime, playing: !v.paused }
    setOriginal((o) => !o)
  }

  const resumed = () => {
    const v = video.current
    const r = resume.current
    if (!v || !r) return
    resume.current = null
    v.currentTime = r.time
    if (r.playing) void v.play().catch(() => {})
  }

  const copy = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url)
      setCopied(true)
      setTimeout(() => setCopied(false), 2000)
    } catch {
      // No clipboard here: the link is there to copy by hand.
    }
  }

  const share = async () => {
    setError('')
    setBusy(true)
    try {
      const made = await post<{ url: string }>(`/api/cloud/clips/${encodeURIComponent(id)}/link`)
      setLink(made.url)
      await copy(made.url)
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }

  const rename = async (e: FormEvent) => {
    e.preventDefault()
    if (!clip || !name.trim() || name.trim() === clip.title) return setRenaming(false)
    setError('')
    try {
      await patch(`/api/cloud/clips/${encodeURIComponent(id)}`, { title: name.trim() })
      setClip({ ...clip, title: name.trim() })
      setRenaming(false)
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }

  const remove = async () => {
    setError('')
    setBusy(true)
    try {
      await del(`/api/cloud/clips/${encodeURIComponent(id)}`)
      navigate('/?deleted=1')
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setBusy(false)
    }
  }

  if (clip === undefined) return <Loading />
  if (clip === null)
    return error ? (
      <Notice title="Something went wrong" text={error} button={{ label: 'Your clips', href: '/' }} />
    ) : (
      <Notice title="This clip isn’t here" text="It may have been deleted for good." button={{ label: 'Your clips', href: '/' }} />
    )
  if (clip.deleted_at)
    return (
      <Notice
        title="This clip is in Recently deleted"
        text="Restore it there to watch or share it again."
        button={{ label: 'Recently deleted', href: '/deleted' }}
      />
    )
  if (clip.state !== 'ready')
    return <Notice title="Still uploading" text="It plays here once HasteClip has uploaded it." button={{ label: 'Your clips', href: '/' }} />

  return (
    <Page title={clip.title || 'Clip'} bar={<Nav />}>
      <div className="watch">
        <div className="player">
          <video
            ref={video}
            key={original ? 'original' : 'copy'}
            src={clipUrl(clip.id, 'video', original)}
            poster={clip.has_thumb ? clipUrl(clip.id, 'thumb') : undefined}
            controls
            playsInline
            preload="metadata"
            onLoadedMetadata={resumed}
            style={{ aspectRatio: `${clip.width} / ${clip.height}` }}
          />
        </div>
        <div className="watch-info">
          {renaming ? (
            <form className="rename" onSubmit={rename}>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                onKeyDown={(e) => e.key === 'Escape' && setRenaming(false)}
                onBlur={() => setRenaming(false)}
                aria-label="Name"
                maxLength={200}
                autoFocus
              />
            </form>
          ) : (
            <h1>
              <button className="title-button" type="button" onClick={() => setRenaming(true)} title="Rename">
                {clip.title || 'Clip'}
              </button>
            </h1>
          )}
          <p className="meta">
            {clip.game && <span>{clip.game}</span>}
            <span>{length(clip.duration_ms)}</span>
            {clip.recorded_at && <span>{date(clip.recorded_at)}</span>}
          </p>
        </div>
        <ErrorText>{error}</ErrorText>
        <div className="row-actions">
          {clip.has_web && (
            <button className="button quiet" type="button" aria-pressed={original} onClick={switchQuality}>
              Original quality
            </button>
          )}
          <a className="button quiet" href={clipUrl(clip.id, 'download')} download>
            Download original
          </a>
          {!link && (
            <button className="button quiet" type="button" onClick={share} disabled={busy}>
              Share link
            </button>
          )}
          <button className="button quiet danger-text" type="button" onClick={remove} disabled={busy}>
            Delete
          </button>
        </div>
        {link && (
          <div className="link-row">
            <input value={link} readOnly aria-label="Share link" onFocus={(e) => e.target.select()} />
            <button className="button" type="button" onClick={() => copy(link)}>
              {copied ? 'Copied' : 'Copy link'}
            </button>
          </div>
        )}
        <p className="fine">
          <Link href="/">Back to your clips</Link>
        </p>
      </div>
    </Page>
  )
}
