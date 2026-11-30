// Recently deleted: clips stay 30 days after they're deleted, then go for
// good. Restore takes one back; Delete now doesn't wait.

import { useCallback, useEffect, useState } from 'react'
import { del, get, getAccount, post, type CloudClip } from '../api'
import { ago, date } from '../format'
import { navigate, query } from '../router'
import { ErrorText, Loading, Nav, Page } from '../ui'
import { Thumb } from './Clips'

const KEPT_DAYS = 30

export function Deleted() {
  const [clips, setClips] = useState<CloudClip[] | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState<string | null>(null)

  const load = useCallback(async () => {
    try {
      if (!(await getAccount())) return navigate(`/login${query({ next: '/deleted' })}`, { replace: true })
      const all = await get<CloudClip[]>('/api/cloud/clips')
      setClips(all.filter((c) => c.deleted_at))
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }, [])

  useEffect(() => {
    void load()
  }, [load])

  const act = async (id: string, what: () => Promise<unknown>) => {
    setError('')
    setBusy(id)
    try {
      await what()
      await load()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(null)
    }
  }

  if (!clips)
    return error ? (
      <Page title="Recently deleted" bar={<Nav />}>
        <ErrorText>{error}</ErrorText>
      </Page>
    ) : (
      <Loading />
    )
  return (
    <Page title="Recently deleted" bar={<Nav />}>
      <div className="library">
        <h1>Recently deleted</h1>
        <p className="lead">Clips you delete stay here for {KEPT_DAYS} days, then go for good. Their links work again if you restore them.</p>
        <ErrorText>{error}</ErrorText>
        {clips.length === 0 ? (
          <p className="fine">Nothing’s here.</p>
        ) : (
          <ul className="rows deleted">
            {clips.map((c) => {
              const goes = new Date(new Date(c.deleted_at!).getTime() + KEPT_DAYS * 86_400_000)
              return (
                <li key={c.id}>
                  <Thumb clip={c} />
                  <div>
                    <strong>{c.title || 'Clip'}</strong>
                    <span>
                      Deleted {ago(c.deleted_at!)}. Goes for good on {date(goes)}.
                    </span>
                  </div>
                  <div className="row-buttons">
                    <button className="button quiet small" type="button" disabled={busy === c.id} onClick={() => act(c.id, () => post(`/api/cloud/clips/${encodeURIComponent(c.id)}/restore`))}>
                      Restore
                    </button>
                    <button
                      className="button quiet small danger-text"
                      type="button"
                      disabled={busy === c.id}
                      onClick={() => act(c.id, () => del(`/api/cloud/clips/${encodeURIComponent(c.id)}?now=1`))}
                    >
                      Delete now
                    </button>
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </Page>
  )
}
