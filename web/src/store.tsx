// The signed-in account, its clips and its storage: asked for once, kept up
// to date (when the tab comes back, and while clips are uploading), and
// changed in place at once, put back if the server says no.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ApiError, cloud, getAccount, getConfig, said, type Account, type ClipChange, type CloudClip, type Config, type Meta, type Storage } from './api'
import { fileForTitle } from './library/model'
import { navigate, query } from './router'

type Store = {
  account: Account | undefined
  config: Config | undefined
  /** `null`: cloud storage isn't on this server (yet). */
  storage: Storage | null | undefined
  clips: CloudClip[] | undefined
  /** Why the clips couldn't be had, if they couldn't. */
  error: string
  reload: () => Promise<void>
  reloadAccount: () => Promise<void>
  /** Change clips' details (their name, folder, collections or markers). */
  change: (ids: string[], c: (clip: CloudClip) => ClipChange) => Promise<void>
  /** To Recently deleted, or back out; or gone for good. */
  remove: (ids: string[]) => Promise<void>
  restore: (ids: string[]) => Promise<void>
  deleteNow: (ids: string[]) => Promise<void>
  share: (id: string) => Promise<string>
  unshare: (id: string) => Promise<void>
}

const Ctx = createContext<Store | null>(null)

export function useStore(): Store {
  const s = useContext(Ctx)
  if (!s) throw new Error('useStore outside its provider')
  return s
}

/** A clip's details with a change made in them, as the server makes it. */
function changed(meta: Meta | null, c: ClipChange): Meta {
  const m: Meta = { ...(meta ?? {}) }
  if (c.title !== undefined) {
    m.title = c.title.trim()
    if (m.file) m.file = fileForTitle(m.file, c.title)
  }
  if (c.folder !== undefined) {
    const f = c.folder.trim()
    m.folder = f || null
    m.game = f || null
  }
  if (c.collections !== undefined) m.collections = c.collections
  if (c.markers !== undefined) m.moments = { ...(m.moments ?? {}), markers: [...c.markers].sort((a, b) => a - b) }
  return m
}

const LOOK_EVERY = 20_000

export function StoreProvider({ children }: { children: ReactNode }) {
  const [account, setAccount] = useState<Account | undefined>()
  const [config, setConfig] = useState<Config | undefined>()
  const [storage, setStorage] = useState<Storage | null | undefined>()
  const [clips, setClips] = useState<CloudClip[] | undefined>()
  const [error, setError] = useState('')
  const looked = useRef(0)

  const loadClips = useCallback(async () => {
    looked.current = Date.now()
    const [list, room] = await Promise.allSettled([cloud.list(), cloud.storage()])
    if (list.status === 'fulfilled') {
      setClips(list.value)
      setError('')
    } else if (list.reason instanceof ApiError && list.reason.status === 404) {
      setClips([])
    } else {
      setError(said(list.reason))
      setClips((c) => c ?? [])
    }
    if (room.status === 'fulfilled') setStorage(room.value)
    else if (room.reason instanceof ApiError && room.reason.status === 404) setStorage(null)
  }, [])

  const reloadAccount = useCallback(async () => {
    try {
      const a = await getAccount()
      if (!a) {
        navigate(`/login${query({ next: location.pathname + location.search })}`, { replace: true })
        return
      }
      setAccount(a)
    } catch (e) {
      setError(said(e))
    }
  }, [])

  useEffect(() => {
    getConfig().then(setConfig, () => {})
    void (async () => {
      await reloadAccount()
      await loadClips()
    })()
  }, [reloadAccount, loadClips])

  // Fresh again when the tab comes back, and every few seconds while a
  // clip's still on its way up.
  useEffect(() => {
    const back = () => {
      if (document.visibilityState === 'visible' && Date.now() - looked.current > LOOK_EVERY) void loadClips()
    }
    document.addEventListener('visibilitychange', back)
    return () => document.removeEventListener('visibilitychange', back)
  }, [loadClips])
  const uploading = clips?.some((c) => c.state !== 'ready' && !c.deleted_at)
  useEffect(() => {
    if (!uploading) return
    const t = window.setInterval(() => void loadClips(), 5000)
    return () => window.clearInterval(t)
  }, [uploading, loadClips])

  /** Change clips here at once; if the server says no, put them back. */
  const optimistic = useCallback(
    async (ids: string[], edit: (c: CloudClip) => CloudClip | null, send: (id: string) => Promise<unknown>) => {
      let before: CloudClip[] | undefined
      setClips((list) => {
        before = list
        return list?.flatMap((c) => {
          if (!ids.includes(c.id)) return [c]
          const e = edit(c)
          return e ? [e] : []
        })
      })
      const results = await Promise.allSettled(ids.map(send))
      const failed = results.find((r) => r.status === 'rejected') as PromiseRejectedResult | undefined
      if (failed) {
        setClips(before)
        void loadClips()
        throw failed.reason
      }
      // The room changed (deletes), and links show their addresses.
      void cloud.storage().then(setStorage, () => {})
    },
    [loadClips],
  )

  const value = useMemo<Store>(
    () => ({
      account,
      config,
      storage,
      clips,
      error,
      reload: loadClips,
      reloadAccount,
      change: async (ids, c) => {
        const wanted = new Map((clips ?? []).filter((x) => ids.includes(x.id)).map((x) => [x.id, c(x)]))
        await optimistic(
          ids,
          (x) => ({ ...x, meta: changed(x.meta, wanted.get(x.id) ?? {}) }),
          (id) => cloud.change(id, wanted.get(id) ?? {}),
        )
      },
      remove: (ids) => optimistic(ids, (x) => ({ ...x, deleted_at: new Date().toISOString() }), (id) => cloud.remove(id)),
      restore: (ids) => optimistic(ids, (x) => ({ ...x, deleted_at: null }), (id) => cloud.restore(id)),
      deleteNow: (ids) => optimistic(ids, () => null, (id) => cloud.remove(id, true)),
      share: async (id) => {
        const l = await cloud.share(id)
        setClips((list) => list?.map((c) => (c.id === id ? { ...c, link: l.url, link_views: c.link_views ?? 0 } : c)))
        return l.url
      },
      unshare: (id) => optimistic([id], (x) => ({ ...x, link: null, link_views: null }), (i) => cloud.unshare(i)),
    }),
    [account, config, storage, clips, error, loadClips, reloadAccount, optimistic],
  )

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>
}
