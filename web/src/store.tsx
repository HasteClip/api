// The signed-in account, its clips and its storage: asked for once, kept up
// to date (when the tab comes back, and while clips are uploading), and
// changed in place at once, put back if the server says no.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { ApiError, cloud, getAccount, getConfig, newId, said, type Account, type ClipChange, type CloudClip, type Config, type Meta, type Storage } from './api'
import { collectionsIndex, fileForTitle, NO_COLLECTIONS, type Collection, type Collections } from './library/model'
import { navigate, query } from './router'

type Store = {
  account: Account | undefined
  config: Config | undefined
  /** `null`: cloud storage isn't on this server (yet). */
  storage: Storage | null | undefined
  clips: CloudClip[] | undefined
  /** The account's collections (in the cloud, the same on every computer). */
  collections: Collections
  /** Why the clips couldn't be had, if they couldn't. */
  error: string
  reload: () => Promise<void>
  reloadAccount: () => Promise<void>
  /** Change clips' details (their name, folder, collections or markers). */
  change: (ids: string[], c: (clip: CloudClip) => ClipChange) => Promise<void>
  /** To Recently deleted (from everywhere, or only from the cloud: the
   *  computers that have them keep theirs), or back out; or gone for good. */
  remove: (ids: string[]) => Promise<void>
  removeFromCloud: (ids: string[]) => Promise<void>
  restore: (ids: string[]) => Promise<void>
  deleteNow: (ids: string[]) => Promise<void>
  share: (id: string) => Promise<string>
  unshare: (id: string) => Promise<void>
  /** A new collection (its id), and rename or delete one. Its clips stay
   *  when it's deleted. */
  createCollection: (name: string) => Promise<string>
  renameCollection: (id: string, name: string) => Promise<void>
  deleteCollection: (id: string) => Promise<void>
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
  const [collections, setCollections] = useState<Collection[]>([])
  const [error, setError] = useState('')
  const looked = useRef(0)

  const loadClips = useCallback(async () => {
    looked.current = Date.now()
    const [list, room, cols] = await Promise.allSettled([cloud.list(), cloud.storage(), cloud.collections()])
    if (cols.status === 'fulfilled') setCollections(cols.value.filter((c) => !c.deleted).map(({ id, name }) => ({ id, name })))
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

  // Word of changes as they happen, wherever they're made (the app, another
  // computer, another tab), while the page is in front: the clips come again
  // only when something changed. The server holds the question until then
  // (or 50 s); hidden, the page lets go of it, and asks again when it's back.
  const live = useRef(false)
  useEffect(() => {
    let stopped = false
    let since: number | null = null
    let asking: AbortController | null = null
    let pause = 2000
    const hidden = () => document.visibilityState !== 'visible'
    const letGo = () => {
      if (hidden()) asking?.abort()
    }
    const run = async () => {
      while (!stopped) {
        if (hidden()) {
          await new Promise((r) => setTimeout(r, 1000))
          continue
        }
        asking = new AbortController()
        try {
          const v = await cloud.changes(since, asking.signal)
          if (since !== null && v !== since) void loadClips()
          since = v
          live.current = true
          pause = 2000
        } catch (e) {
          if (stopped || asking.signal.aborted) continue
          live.current = false
          // An older server, or signed out: as before (below).
          if (e instanceof ApiError && (e.status === 404 || e.status === 401)) return
          await new Promise((r) => setTimeout(r, pause))
          pause = Math.min(pause * 2, 60_000)
        }
      }
    }
    document.addEventListener('visibilitychange', letGo)
    void run()
    return () => {
      stopped = true
      asking?.abort()
      document.removeEventListener('visibilitychange', letGo)
    }
  }, [loadClips])

  // Without that word: fresh again when the tab comes back, and every few
  // seconds while a clip's still on its way up.
  useEffect(() => {
    const back = () => {
      if (!live.current && document.visibilityState === 'visible' && Date.now() - looked.current > LOOK_EVERY) void loadClips()
    }
    document.addEventListener('visibilitychange', back)
    return () => document.removeEventListener('visibilitychange', back)
  }, [loadClips])
  const uploading = clips?.some((c) => c.state !== 'ready' && !c.deleted_at)
  useEffect(() => {
    if (!uploading) return
    const t = window.setInterval(() => {
      if (!live.current) void loadClips()
    }, 5000)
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

  const cols = useMemo(() => (collections.length ? collectionsIndex(collections) : NO_COLLECTIONS), [collections])

  /** Change the collections here at once; if the server says no, put them
   *  back. */
  const changeCollections = useCallback(async (edit: (l: Collection[]) => Collection[], send: () => Promise<unknown>) => {
    let before: Collection[] = []
    setCollections((l) => {
      before = l
      return edit(l)
    })
    try {
      await send()
    } catch (e) {
      setCollections(before)
      throw e
    }
  }, [])

  const value = useMemo<Store>(
    () => ({
      account,
      config,
      storage,
      clips,
      collections: cols,
      error,
      reload: loadClips,
      reloadAccount,
      change: async (ids, c) => {
        const mine = (clips ?? []).filter((x) => ids.includes(x.id))
        const wanted = new Map(mine.map((x) => [x.id, c(x)]))
        const from = new Map(mine.map((x) => [x.id, x.meta_version]))
        let again = false
        // Made from the details as this page has them; saved elsewhere since
        // (the app, another computer), it's made again on the latest, so
        // neither change is lost.
        const send = async (id: string) => {
          let change = wanted.get(id) ?? {}
          let version = from.get(id)
          for (let tries = 0; ; tries++) {
            try {
              return await cloud.change(id, { ...change, version })
            } catch (e) {
              const latest = e instanceof ApiError && e.status === 409 && tries < 3 ? (await cloud.list()).find((x) => x.id === id) : undefined
              if (!latest) throw e
              change = c(latest)
              version = latest.meta_version
              again = true
            }
          }
        }
        await optimistic(ids, (x) => ({ ...x, meta: changed(x.meta, wanted.get(x.id) ?? {}) }), send)
        // Merged with a change made elsewhere: as the server has it now.
        if (again) void loadClips()
      },
      remove: (ids) => optimistic(ids, (x) => ({ ...x, deleted_at: new Date().toISOString(), deleted_everywhere: true }), (id) => cloud.remove(id)),
      removeFromCloud: (ids) => optimistic(ids, (x) => ({ ...x, deleted_at: new Date().toISOString(), deleted_everywhere: false }), (id) => cloud.removeFromCloud(id)),
      restore: (ids) => optimistic(ids, (x) => ({ ...x, deleted_at: null }), (id) => cloud.restore(id)),
      deleteNow: (ids) => optimistic(ids, () => null, (id) => cloud.remove(id, true)),
      share: async (id) => {
        const l = await cloud.share(id)
        setClips((list) => list?.map((c) => (c.id === id ? { ...c, link: l.url, link_views: c.link_views ?? 0 } : c)))
        return l.url
      },
      unshare: (id) => optimistic([id], (x) => ({ ...x, link: null, link_views: null }), (i) => cloud.unshare(i)),
      createCollection: async (name) => {
        const id = newId()
        await changeCollections((l) => [...l, { id, name: name.trim() }], () => cloud.putCollection(id, name))
        return id
      },
      renameCollection: (id, name) => changeCollections((l) => l.map((c) => (c.id === id ? { ...c, name: name.trim() } : c)), () => cloud.putCollection(id, name)),
      deleteCollection: (id) => changeCollections((l) => l.filter((c) => c.id !== id), () => cloud.deleteCollection(id)),
    }),
    [account, config, storage, clips, cols, error, loadClips, reloadAccount, optimistic, changeCollections],
  )

  return <Ctx.Provider value={value}>{children}</Ctx.Provider>
}
