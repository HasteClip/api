// A clip, as the app's player shows it (`viewer.rs`): the header (back, its
// name, previous and next among the clips you came from, Share and ⋯), the
// picture with its colours around it, the transport (moments, play, speed,
// sound, fullscreen) and the timeline. The app's keys work here too.

import {
  ArrowCounterClockwise,
  BookmarkSimple,
  CaretLeft,
  CaretRight,
  CloudX,
  CornersIn,
  CornersOut,
  DotsThree,
  DownloadSimple,
  Export,
  FolderSimple,
  FolderSimplePlus,
  Gauge,
  Info,
  Keyboard,
  LinkSimple,
  Pause,
  PencilSimple,
  Play,
  SkipBack,
  SkipForward,
  SpeakerHigh,
  SpeakerX,
  Trash,
} from '@phosphor-icons/react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { clipUrl, type CloudClip } from '../api'
import { timecode } from '../format'
import { useClipActions } from '../library/actions'
import { allHeld, deleteWord, filterOf, filterPath, inFilter, isEdited, isLive, newestVersion, pinsOf, sorted, sourceTime, spanOf, titleOf, type Filter, type Pin } from '../library/model'
import { navigate, query, useLocation } from '../router'
import { useStore } from '../store'
import { Button } from '../ui/Button'
import { useDark } from '../ui/dark'
import { Dialog } from '../ui/Dialog'
import { Menu, spotUnder, useMenu, type MenuEntry } from '../ui/Menu'
import { useToast } from '../ui/Toast'
import { StageLight } from './StageLight'
import { Timeline } from './Timeline'
import { aheadOf, autoStart, codecName, kbpsOf, pictureName, playsCodec, readChoice, readStruggle, saveChoice, saveStruggle, StallWatch, type Choice, type Connection, type Version } from './quality'
import { parseWave, type Wave } from './wave'

const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2]
const SOUND = 'hasteclip:player-sound'
const mac = navigator.platform.startsWith('Mac')

function readSound(): { volume: number; muted: boolean } {
  try {
    const s = JSON.parse(localStorage.getItem(SOUND) ?? '') as { volume: number; muted: boolean }
    if (typeof s.volume === 'number') return s
  } catch {
    // The defaults, then.
  }
  return { volume: 1, muted: false }
}

let lastSpeed = 1

export function Player({ id }: { id: string }) {
  const store = useStore()
  const loc = useLocation()
  const inPath = loc.query.get('in')
  const from: Filter = (inPath && filterOf(inPath)) || { kind: 'all' }
  const clip = useMemo(() => (store.clips ? newestVersion(store.clips, id) : undefined), [store.clips, id])

  // An older version's address: on to the newest.
  useEffect(() => {
    if (clip && clip.id !== id) navigate(`/clips/${encodeURIComponent(clip.id)}${query({ in: inPath })}`, { replace: true })
  }, [clip, id, inPath])

  useEffect(() => {
    document.title = `${clip ? titleOf(clip) : 'Clip'} · HasteClip`
  }, [clip])

  const back = filterPath(clip && !isLive(clip) ? { kind: 'deleted' } : from)
  if (store.clips === undefined) return <div className="player loading" />
  if (!clip)
    return (
      <Gone
        title="This clip isn’t here"
        text="It was deleted for good, or the address isn’t quite right."
        back={back}
      />
    )
  if (clip.state !== 'ready')
    return <Gone title="It’s still uploading" text="It plays here once HasteClip on your computer has finished backing it up." back={back} />
  return <Watch key={clip.id} clip={clip} from={from} back={back} />
}

function Gone({ title, text, back }: { title: string; text: string; back: string }) {
  return (
    <div className="player">
      <header className="player-head">
        <Button kind="ghost" icon={<CaretLeft size={18} weight="bold" />} tip="Back" keys="Esc" onClick={() => navigate(back)} />
      </header>
      <div className="player-gone">
        <h1>{title}</h1>
        <p>{text}</p>
        <Button onClick={() => navigate(back)}>Back to your clips</Button>
      </div>
    </div>
  )
}

function Watch({ clip, from, back }: { clip: CloudClip; from: Filter; back: string }) {
  const store = useStore()
  const toast = useToast()
  const actions = useClipActions({ filter: from })
  const root = useRef<HTMLDivElement>(null)
  const video = useRef<HTMLVideoElement>(null)
  const [playing, setPlaying] = useState(false)
  const [time, setTime] = useState(0)
  const [length, setLength] = useState(clip.duration_ms / 1000)
  const [sound, setSound] = useState(readSound)
  const [speed, setSpeed] = useState(lastSpeed)
  const [full, setFull] = useState(false)
  // The stage is kept darker in the dark palette (and fullscreen is dark).
  const dark = useDark()
  const [idle, setIdle] = useState(false)
  const [flash, setFlash] = useState<{ play: boolean; n: number } | null>(null)
  const [keysOpen, setKeysOpen] = useState(false)
  const menu = useMenu()
  const [entries, setEntries] = useState<MenuEntry[]>([])
  const resume = useRef<{ at: number; play: boolean } | null>(null)
  // Switched to while paused: it waits for a press, not for data.
  const heldPaused = useRef(false)
  // Its sound, as the app summarised it, for the timeline.
  const [wave, setWave] = useState<Wave | null>(null)
  const held = useRef(false)
  const deleted = !isLive(clip)
  const title = titleOf(clip)
  const pins = useMemo(() => pinsOf(clip), [clip])
  const edited = isEdited(clip)

  // Which version plays: the clip itself, or its lighter version where it
  // has one (see `quality.ts`). Auto starts with the clip itself where the
  // browser plays it and the connection isn't known to be too slow, and
  // steps down if it stalls; a version chosen in Quality is kept.
  const hasLight = clip.has_web
  const kbps = kbpsOf(clip.video_size, clip.duration_ms)
  const playsOriginal = useMemo(() => playsCodec(clip.codec, (t) => document.createElement('video').canPlayType(t)), [clip.codec])
  // It was tried here, and the browser couldn't play it after all.
  const [originalFails, setOriginalFails] = useState(false)
  const canOriginal = playsOriginal && !originalFails
  const [choice, setChoice] = useState<Choice>(readChoice)
  const [autoVersion, setAutoVersion] = useState<Version>(() =>
    autoStart({ kbps, playsOriginal, connection: (navigator as { connection?: Connection }).connection, struggle: readStruggle(), now: Date.now() }),
  )
  const chose = canOriginal || choice !== 'original' ? choice : 'auto'
  const versionFor = (c: Choice): Version => (!hasLight ? 'original' : !canOriginal ? 'light' : c === 'auto' ? autoVersion : c)
  const version = versionFor(chose)
  const names: Record<Version, string> = {
    original: pictureName(clip.width, clip.height) ?? 'Original',
    light: pictureName(clip.web_width, clip.web_height) ?? 'Lighter',
  }
  const src = clipUrl(clip.id, 'video', { original: hasLight && version === 'original' })

  // Previous and next: the clips where it was opened from, newest first.
  const list = useMemo(() => {
    const all = store.clips ?? []
    const f: Filter = deleted ? { kind: 'deleted' } : from
    return sorted(
      all.filter((c) => inFilter(c, f, store.collections) && c.state === 'ready'),
      'newest',
    )
  }, [store.clips, store.collections, from, deleted])
  const at = list.findIndex((c) => c.id === clip.id)
  const prev = at > 0 ? list[at - 1] : undefined
  const next = at >= 0 ? list[at + 1] : undefined
  const open = useCallback(
    (c: CloudClip) => navigate(`/clips/${encodeURIComponent(c.id)}${query({ in: from.kind === 'all' ? null : filterPath(from) })}`, { replace: true }),
    [from],
  )

  useEffect(() => {
    setWave(null)
    if (!clip.has_wave) return
    let live = true
    fetch(clipUrl(clip.id, 'wave'), { credentials: 'same-origin' })
      .then((r) => (r.ok ? r.arrayBuffer() : null))
      .then((b) => {
        if (live && b) setWave(parseWave(b))
      })
      .catch(() => {})
    return () => {
      live = false
    }
  }, [clip.id, clip.has_wave])

  // The time, smoothly while it plays.
  useEffect(() => {
    if (!playing) return
    let raf = 0
    const tick = () => {
      if (video.current) setTime(video.current.currentTime)
      raf = requestAnimationFrame(tick)
    }
    raf = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(raf)
  }, [playing])

  useEffect(() => {
    const v = video.current
    if (!v) return
    v.volume = sound.volume
    v.muted = sound.muted
    try {
      localStorage.setItem(SOUND, JSON.stringify(sound))
    } catch {
      // Kept until the page closes.
    }
  }, [sound])

  useEffect(() => {
    if (video.current) video.current.playbackRate = speed
    lastSpeed = speed
  }, [speed])

  useEffect(() => {
    const on = () => setFull(document.fullscreenElement === root.current)
    document.addEventListener('fullscreenchange', on)
    return () => document.removeEventListener('fullscreenchange', on)
  }, [])

  // In fullscreen, the controls go with the mouse after a moment.
  useEffect(() => {
    if (!full) return setIdle(false)
    let t = window.setTimeout(() => setIdle(true), 2500)
    const moved = () => {
      setIdle(false)
      window.clearTimeout(t)
      t = window.setTimeout(() => setIdle(true), 2500)
    }
    window.addEventListener('pointermove', moved)
    return () => {
      window.clearTimeout(t)
      window.removeEventListener('pointermove', moved)
    }
  }, [full])

  const seek = useCallback((t: number) => {
    const v = video.current
    if (!v) return
    const to = Math.min(Math.max(t, 0), v.duration || clip.duration_ms / 1000)
    v.currentTime = to
    setTime(to)
  }, [clip.duration_ms])

  const toggle = useCallback(() => {
    const v = video.current
    if (!v) return
    if (v.paused) void v.play().catch(() => {})
    else v.pause()
    setFlash((f) => ({ play: v.paused, n: (f?.n ?? 0) + 1 }))
  }, [])

  const toggleFull = useCallback(() => {
    if (document.fullscreenElement) void document.exitFullscreen()
    else void root.current?.requestFullscreen().catch(() => {})
  }, [])

  const moment = useCallback(
    (dir: 1 | -1) => {
      const t = video.current?.currentTime ?? time
      const target = dir > 0 ? pins.find((p) => p.t > t + 0.05) : [...pins].reverse().find((p) => p.t < t - 0.3)
      if (target) seek(target.t)
    },
    [pins, seek, time],
  )

  // Markers are kept in the recording's time: an edited clip's go through
  // its edit (an edit an older app sent up without it has none to change).
  const span = useMemo(() => spanOf(clip), [clip])
  const markers = clip.meta?.moments?.markers ?? []
  const markerAt = (t: number) => (span ? markers.find((m) => Math.abs(m - sourceTime(span.parts, t)) < 0.05) : undefined)
  const toggleMarker = useCallback(() => {
    if (!span || deleted) return
    const t = Math.round((video.current?.currentTime ?? time) * 100) / 100
    const at = Math.round(sourceTime(span.parts, t) * 100) / 100
    const there = markers.find((m) => Math.abs(m - at) < 0.05)
    const next = there !== undefined ? markers.filter((m) => m !== there) : [...markers, at]
    store.change([clip.id], () => ({ markers: next })).catch((e) => toast({ text: String(e), error: true }))
    toast({ icon: <BookmarkSimple size={18} weight="fill" />, text: there !== undefined ? 'Marker taken away' : `Marker added at ${timecode(t)}` })
  }, [span, deleted, markers, time, clip.id])

  // Once it's gone from the cloud's clips: on to the next, or back.
  const moveOn = useCallback(() => {
    const to = next ?? prev
    if (to) open(to)
    else navigate(back)
  }, [next, prev, open, back])
  // Asked first ("Delete from your library?"), then on to the next.
  const removeClip = useCallback(() => actions.askDelete([clip.id], moveOn), [actions, clip.id, moveOn])

  // Scrolling over the picture or the controls scrubs, as in the app: a
  // timeline's width of scrolling goes through the whole clip, down or left
  // going forward. It pauses meanwhile, and plays on after if it was.
  const scrolling = useRef<{ was: boolean; timer: number } | null>(null)
  const onWheel = (e: React.WheelEvent) => {
    const v = video.current
    if (!v) return
    const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? (root.current?.clientHeight ?? 800) : 1
    const px = (e.deltaX + e.deltaY) * unit
    if (!px) return
    const across = Math.max(200, (root.current?.clientWidth ?? 1000) - 28)
    scrolling.current ??= { was: !v.paused, timer: 0 }
    window.clearTimeout(scrolling.current.timer)
    v.pause()
    seek(v.currentTime + (px / across) * (Number.isFinite(v.duration) ? v.duration : length))
    scrolling.current.timer = window.setTimeout(() => {
      const was = scrolling.current?.was
      scrolling.current = null
      if (was) void video.current?.play().catch(() => {})
    }, 250)
  }

  // Another version, from where this one is.
  const holdPlace = () => {
    const v = video.current
    // Playing, or still to start by itself: the next plays on.
    const going = !!v && (!v.paused || (v.autoplay && v.played.length === 0 && !heldPaused.current))
    resume.current = v ? { at: v.currentTime, play: going } : null
  }
  const pick = (c: Choice) => {
    saveChoice(c)
    if (versionFor(c) !== version) holdPlace()
    setChoice(c)
  }
  // The browser can't play the clip itself after all (a codec it didn't
  // say it lacked): the lighter version, from here.
  const originalFailed = () => {
    if (!hasLight || version !== 'original') return
    holdPlace()
    setOriginalFails(true)
    toast({ icon: <Info size={18} />, text: `This browser can’t play the original, so ${names.light} plays instead` })
  }

  // Auto, on the clip itself: if it stalls, the connection can't keep up,
  // and the lighter version takes over from there (remembered a while, so
  // the next clip as heavy starts with it).
  useEffect(() => {
    if (!hasLight || chose !== 'auto' || version !== 'original') return
    const watch = new StallWatch()
    const seeking = () => watch.seeked(performance.now())
    const v0 = video.current
    v0?.addEventListener('seeking', seeking)
    const timer = window.setInterval(() => {
      const v = video.current
      if (!v) return
      // Still to start by itself: the browser holds playing back until
      // enough has come in, which a slow connection never brings.
      const starting = v.paused && v.autoplay && v.played.length === 0 && !heldPaused.current && v.readyState < HTMLMediaElement.HAVE_ENOUGH_DATA
      // A hidden tab may be held back: not the connection's doing.
      const state =
        document.hidden || ((v.paused || v.ended) && !starting) ? 'idle' : starting || v.readyState < HTMLMediaElement.HAVE_FUTURE_DATA ? 'waiting' : 'playing'
      if (!watch.tick(performance.now(), state, aheadOf(v.buffered, v.currentTime))) return
      window.clearInterval(timer)
      saveStruggle({ kbps, at: Date.now() })
      holdPlace()
      setAutoVersion('light')
      toast({ icon: <Gauge size={18} />, text: `Switched to ${names.light} to keep it playing` })
    }, 250)
    return () => {
      window.clearInterval(timer)
      v0?.removeEventListener('seeking', seeking)
    }
    // Once per version that plays (`names`, `kbps` and `toast` stay put).
  }, [hasLight, chose, version, src])

  // The app's keys.
  useEffect(() => {
    const keys = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement).closest('input, textarea') || document.querySelector('.menu, .dialog')) return
      const v = video.current
      if (!v) return
      const mod = mac ? e.metaKey : e.ctrlKey
      const frame = 1 / 60
      const did = () => e.preventDefault()
      switch (e.key) {
        case ' ':
        case 'k':
        case 'K':
          did()
          return toggle()
        case 'ArrowLeft':
          did()
          return seek(v.currentTime - 5)
        case 'ArrowRight':
          did()
          return seek(v.currentTime + 5)
        case 'j':
        case 'J':
          return seek(v.currentTime - 10)
        case 'l':
        case 'L':
          return seek(v.currentTime + 10)
        case ',':
          v.pause()
          return seek(v.currentTime - frame)
        case '.':
          v.pause()
          return seek(v.currentTime + frame)
        case '[':
          return moment(-1)
        case ']':
          return moment(1)
        case 'b':
        case 'B':
          return toggleMarker()
        case 'Home':
          did()
          return seek(0)
        case 'End':
          did()
          return seek(v.duration)
        case 'm':
        case 'M':
          return setSound((s) => ({ ...s, muted: !s.muted }))
        case '<':
          return setSpeed((s) => SPEEDS[Math.max(0, SPEEDS.indexOf(s) - 1)] ?? 1)
        case '>':
          return setSpeed((s) => SPEEDS[Math.min(SPEEDS.length - 1, SPEEDS.indexOf(s) + 1)] ?? 1)
        case 'f':
        case 'F':
          if (mod) return
          return toggleFull()
        case 'q':
        case 'Q':
          if (prev) open(prev)
          return
        case 'e':
        case 'E':
          if (next) open(next)
          return
        case 'F2':
          did()
          if (!deleted) actions.rename(clip)
          return
        case 'Delete':
          did()
          return deleted ? actions.forget([clip.id]) : removeClip()
        case 'Backspace':
          if (!mod) return
          did()
          return deleted ? actions.forget([clip.id]) : removeClip()
        case '?':
          return setKeysOpen(true)
        case 'Escape':
          if (document.fullscreenElement) return
          return navigate(back)
      }
    }
    window.addEventListener('keydown', keys)
    return () => window.removeEventListener('keydown', keys)
  }, [toggle, seek, moment, toggleMarker, toggleFull, prev, next, open, deleted, actions, clip, removeClip, back])

  const showMenu = (list: MenuEntry[], at: { x: number; y: number; right?: boolean }) => {
    setEntries(list)
    menu.open(at)
  }

  const moreMenu = (): MenuEntry[] =>
    deleted
      ? [
          { label: 'Keyboard shortcuts', icon: <Keyboard size={16} />, keys: '?', onSelect: () => setKeysOpen(true) },
          'sep',
          { label: 'Delete now…', icon: <Trash size={16} />, danger: true, onSelect: () => actions.forget([clip.id]) },
        ]
      : [
          { label: 'Add to collection', icon: <FolderSimplePlus size={16} />, items: actions.collectionMenu([clip.id]) },
          actions.folders.length > 0 && { label: 'Move to', icon: <FolderSimple size={16} />, items: actions.moveMenu([clip.id]) },
          { label: 'Rename…', icon: <PencilSimple size={16} />, keys: 'F2', onSelect: () => actions.rename(clip) },
          span && {
            label: markerAt(time) !== undefined ? 'Take away the marker here' : 'Add a marker here',
            icon: <BookmarkSimple size={16} />,
            keys: 'B',
            onSelect: toggleMarker,
          },
          'sep',
          { label: 'Download', icon: <DownloadSimple size={16} />, onSelect: () => actions.download([clip.id]) },
          edited &&
            clip.original_size > 0 && {
              label: 'Download the recording',
              icon: <DownloadSimple size={16} />,
              onSelect: () => (location.href = clipUrl(clip.id, 'download', { recording: true })),
            },
          // Out of the cloud: where it's kept, not a delete.
          allHeld([clip]) && { label: 'Remove from cloud', icon: <CloudX size={16} />, onSelect: () => actions.removeFromCloudThen([clip.id], moveOn) },
          { label: 'Keyboard shortcuts', icon: <Keyboard size={16} />, keys: '?', onSelect: () => setKeysOpen(true) },
          'sep',
          { label: `${deleteWord([clip])}…`, icon: <Trash size={16} />, keys: 'Del', danger: true, onSelect: removeClip },
        ]

  // The versions, by their pictures: Auto (saying what it plays now), the
  // clip itself, and the lighter one.
  const qualityMenu = (): MenuEntry[] => [
    { label: 'Auto', hint: chose === 'auto' ? names[version] : undefined, checked: chose === 'auto', onSelect: () => pick('auto') },
    'sep',
    { label: names.original, hint: 'Original', checked: chose === 'original', disabled: !canOriginal, onSelect: () => pick('original') },
    { label: names.light, hint: names.light === names.original ? 'Lighter' : undefined, checked: chose === 'light', onSelect: () => pick('light') },
    !canOriginal && {
      note: !playsOriginal && codecName(clip.codec) ? `The original is ${codecName(clip.codec)}, which this browser can’t play.` : 'This browser couldn’t play the original.',
    },
  ]

  const speedMenu: MenuEntry[] = SPEEDS.map((s) => ({
    label: s === 1 ? '1×  Normal' : `${s}×`,
    checked: s === speed,
    onSelect: () => setSpeed(s),
  }))

  const pinMenu = (p: Pin, spot: { x: number; y: number }) => {
    if (p.kind !== 'marker' || deleted) return
    showMenu([{ label: 'Remove marker', icon: <Trash size={16} />, onSelect: () => store.change([clip.id], () => ({ markers: markers.filter((m) => Math.abs(m - p.at) > 0.01) })) }], spot)
  }

  const nextMoment = pins.find((p) => p.t > time + 0.05)
  const prevMoment = [...pins].reverse().find((p) => p.t < time - 0.3)

  return (
    <div className={['player', full && 'full', idle && 'idle'].filter(Boolean).join(' ')} ref={root}>
      <header className="player-head">
        <div className="player-head-l">
          <Button kind="ghost" icon={<CaretLeft size={18} weight="bold" />} tip="Back" keys="Esc" onClick={() => navigate(back)} />
          {deleted ? (
            <h1 className="player-title static">{title}</h1>
          ) : (
            <button type="button" className="player-title" onClick={() => actions.rename(clip)} title={`${title}\nRename  (F2)`}>
              <span>{title}</span>
              <PencilSimple size={14} />
            </button>
          )}
        </div>
        {!deleted && list.length > 1 && at >= 0 && (
          <div className="player-head-c">
            <Button kind="ghost" small icon={<CaretLeft size={16} weight="bold" />} tip="Previous clip" keys="Q" disabled={!prev} onClick={() => prev && open(prev)} />
            <span className="player-pos tnum">
              {at + 1} of {list.length}
            </span>
            <Button kind="ghost" small icon={<CaretRight size={16} weight="bold" />} tip="Next clip" keys="E" disabled={!next} onClick={() => next && open(next)} />
          </div>
        )}
        <div className="player-head-r">
          {deleted ? (
            <>
              <Button kind="ghost" icon={<DotsThree size={20} weight="bold" />} tip="More" onClick={(e) => showMenu(moreMenu(), spotUnder(e.currentTarget, true))} />
              <Button kind="primary" icon={<ArrowCounterClockwise size={16} />} onClick={() => void actions.restore([clip.id])}>
                Restore
              </Button>
            </>
          ) : (
            <>
              {clip.link && (
                <Button kind="ghost" small className="player-shared" icon={<LinkSimple size={15} />} tip="Shared with a link: its link, and how often it’s been watched" onClick={() => actions.share(clip)}>
                  Shared
                </Button>
              )}
              <Button kind="primary" icon={<Export size={16} />} onClick={() => actions.share(clip)}>
                <span className="wide-only">Share</span>
              </Button>
              <Button kind="ghost" icon={<DotsThree size={20} weight="bold" />} tip="More" onClick={(e) => showMenu(moreMenu(), spotUnder(e.currentTarget, true))} />
            </>
          )}
        </div>
      </header>

      <div className="stage" onClick={toggle} onDoubleClick={toggleFull} onWheel={onWheel}>
        <StageLight video={video} src={src} poster={clip.has_thumb ? clipUrl(clip.id, 'thumb') : null} dark={dark || full} />
        <video
          ref={video}
          key={src}
          src={src}
          poster={clip.has_thumb ? clipUrl(clip.id, 'thumb') : undefined}
          playsInline
          autoPlay
          preload="auto"
          onLoadedMetadata={(e) => {
            const v = e.currentTarget
            // Sound and no picture: a video codec this browser lacks.
            if (v.videoWidth === 0 && clip.width > 0 && hasLight && version === 'original') {
              originalFailed()
              return
            }
            if (Number.isFinite(v.duration)) setLength(v.duration)
            v.volume = sound.volume
            v.muted = sound.muted
            v.playbackRate = speed
            if (resume.current) {
              v.currentTime = resume.current.at
              heldPaused.current = !resume.current.play
              if (!resume.current.play) v.pause()
              resume.current = null
            }
          }}
          onPlay={() => {
            heldPaused.current = false
            setPlaying(true)
          }}
          onPause={() => {
            setPlaying(false)
            if (video.current) setTime(video.current.currentTime)
          }}
          onEnded={() => setPlaying(false)}
          onSeeked={(e) => setTime(e.currentTarget.currentTime)}
          onError={(e) => {
            const code = e.currentTarget.error?.code
            if (code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED || code === MediaError.MEDIA_ERR_DECODE) originalFailed()
          }}
        />
        {flash && (
          <span key={flash.n} className="flash" aria-hidden>
            {flash.play ? <Play size={34} weight="fill" /> : <Pause size={34} weight="fill" />}
          </span>
        )}
        {playing && sound.muted && (
          <button
            type="button"
            className="muted-pill"
            onClick={(e) => {
              e.stopPropagation()
              setSound((s) => ({ ...s, muted: false }))
            }}
          >
            <SpeakerX size={14} weight="fill" /> Muted
          </button>
        )}
      </div>

      <div className="controls" onWheel={onWheel}>
        <div className="transport">
          <span className="timecode tnum">
            {timecode(time)} <span className="muted">/ {timecode(length)}</span>
          </span>
          <div className="transport-c">
            <Button
              kind="ghost"
              icon={<SkipBack size={18} weight="fill" />}
              tip={prevMoment ? `Back to ${prevMoment.label.toLowerCase()} at ${timecode(prevMoment.t)}` : 'No earlier moment'}
              keys="["
              disabled={!prevMoment}
              onClick={() => moment(-1)}
            />
            <button type="button" className="play" onClick={toggle} aria-label={playing ? 'Pause' : 'Play'}>
              {playing ? <Pause size={18} weight="fill" /> : <Play size={18} weight="fill" />}
            </button>
            <Button
              kind="ghost"
              icon={<SkipForward size={18} weight="fill" />}
              tip={nextMoment ? `Ahead to ${nextMoment.label.toLowerCase()} at ${timecode(nextMoment.t)}` : 'No later moment'}
              keys="]"
              disabled={!nextMoment}
              onClick={() => moment(1)}
            />
          </div>
          <div className="transport-r">
            {hasLight && (
              <Button kind="ghost" small className={version === 'light' ? 'quality on' : 'quality'} tip="Quality" onClick={(e) => showMenu(qualityMenu(), spotUnder(e.currentTarget, true))}>
                {names[version]}
              </Button>
            )}
            <Button kind="ghost" small className={speed !== 1 ? 'on' : ''} tip="Speed" keys="< >" onClick={(e) => showMenu(speedMenu, spotUnder(e.currentTarget, true))}>
              {`${speed}×`}
            </Button>
            <Button
              kind="ghost"
              icon={sound.muted || sound.volume === 0 ? <SpeakerX size={18} /> : <SpeakerHigh size={18} />}
              tip={sound.muted ? 'Unmute' : 'Mute'}
              keys="M"
              onClick={() => setSound((s) => ({ ...s, muted: !s.muted }))}
            />
            <input
              className="volume"
              type="range"
              min={0}
              max={1}
              step={0.01}
              value={sound.muted ? 0 : sound.volume}
              onChange={(e) => setSound({ volume: Number(e.target.value), muted: Number(e.target.value) === 0 })}
              aria-label="Volume"
            />
            <Button kind="ghost" icon={full ? <CornersIn size={18} /> : <CornersOut size={18} />} tip={full ? 'Leave fullscreen' : 'Fullscreen'} keys="F" onClick={toggleFull} />
          </div>
        </div>
        <Timeline
          length={length}
          time={time}
          pins={pins}
          src={clipUrl(clip.id, 'video')}
          aspect={clip.width > 0 && clip.height > 0 ? clip.width / clip.height : 16 / 9}
          wave={wave}
          onSeek={seek}
          onScrub={(holding) => {
            const v = video.current
            if (!v) return
            if (holding) {
              held.current = !v.paused
              v.pause()
            } else if (held.current) void v.play().catch(() => {})
          }}
          onPinMenu={pinMenu}
        />
      </div>

      {menu.at && <Menu at={menu.at} entries={entries} onClose={menu.close} />}
      {actions.element}
      {keysOpen && <KeysDialog onClose={() => setKeysOpen(false)} />}
    </div>
  )
}

const KEYS: [string, string][] = [
  ['Space, K', 'Play or pause'],
  ['← →', 'Back or ahead 5 seconds'],
  ['J, L', 'Back or ahead 10 seconds'],
  [', .', 'One frame back or ahead'],
  ['[ ]', 'Previous or next moment'],
  ['B', 'Add a marker, or take it away'],
  ['Home, End', 'Start or end'],
  ['M', 'Mute'],
  ['< >', 'Slower or faster'],
  ['F', 'Fullscreen'],
  ['Q, E', 'Previous or next clip'],
  ['F2', 'Rename'],
  ['Delete', 'Delete the clip'],
  ['Esc', 'Back to your clips'],
]

function KeysDialog({ onClose }: { onClose: () => void }) {
  return (
    <Dialog
      title="Keyboard shortcuts"
      onClose={onClose}
      width={420}
      buttons={
        <Button kind="primary" onClick={onClose} data-autofocus>
          Done
        </Button>
      }
    >
      <dl className="keys-list">
        {KEYS.map(([k, what]) => (
          <div key={k}>
            <dt>
              <kbd>{k}</kbd>
            </dt>
            <dd>{what}</dd>
          </div>
        ))}
      </dl>
    </Dialog>
  )
}
