// A shared cloud clip's player, on its page (`clip.html`), when the clip
// has a lighter version (720p): Auto plays the clip itself, unless this
// browser can't, the connection is known to be too slow for it, or it
// stalls; a version chosen in Quality is kept on this device. The web app's
// player does the same (`web/src/player/quality.ts`): keep them alike.
// The page's only script: its Content-Security-Policy allows this, by hash.
'use strict'
;(() => {
  const box = document.querySelector('.player[data-light]')
  const video = box && box.querySelector('video')
  const field = document.querySelector('.quality')
  const select = field && field.querySelector('select')
  if (!video || !select) return

  const QUALITY = 'hasteclip:player-quality'
  const SLOW = 'hasteclip:player-slow'
  const SLOW_FOR_MS = 15 * 60 * 1000
  const read = (key) => {
    try {
      return localStorage.getItem(key)
    } catch {
      return null
    }
  }
  const keep = (key, value) => {
    try {
      localStorage.setItem(key, value)
    } catch {
      // Not kept, then.
    }
  }

  const d = box.dataset
  const urls = { original: d.original, light: d.light }
  const kbps = Number(d.kbps) || 0
  const ask = { av1: 'video/mp4; codecs="av01.0.08M.08"', hevc: 'video/mp4; codecs="hvc1.1.6.L120.90"', vp9: 'video/mp4; codecs="vp09.00.40.08"' }[d.codec]
  let playsOriginal = !ask || video.canPlayType(ask) !== ''

  // Where Auto starts. Only Data Saver, or a 2G connection, is trusted to
  // say it's too slow (not Chrome's guess at its speed): a stall says it.
  const slowLink = () => {
    const c = navigator.connection
    return !!c && (!!c.saveData || c.effectiveType === 'slow-2g' || c.effectiveType === '2g')
  }
  const struggledLately = () => {
    try {
      const s = JSON.parse(read(SLOW) || '')
      return Date.now() - s.at < SLOW_FOR_MS && kbps >= s.kbps * 0.8
    } catch {
      return false
    }
  }
  let autoVersion = !playsOriginal || slowLink() || struggledLately() ? 'light' : 'original'

  // A page opened as `?original=1` starts with the clip itself; else the
  // choice kept here.
  const kept = read(QUALITY)
  let choice = d.start === 'original' ? 'original' : ['auto', 'original', 'light'].includes(kept) ? kept : 'auto'
  const version = () => (!playsOriginal ? 'light' : choice === 'auto' ? autoVersion : choice)

  const names = { original: select.options[1].dataset.name, light: select.options[2].dataset.name }
  const show = () => {
    const c = playsOriginal || choice !== 'original' ? choice : 'auto'
    select.value = c
    select.options[0].textContent = c === 'auto' ? `Auto (${names[version()]})` : 'Auto'
    select.options[1].disabled = !playsOriginal
  }

  // The version the video has: the browser picks the first of its sources
  // that it can play, and a switch sets another.
  let playing = null
  const heard = () => {
    playing = video.currentSrc.includes('q=light') ? 'light' : 'original'
  }
  video.addEventListener('loadstart', heard)

  // Another version, from where this one is: a switch, not another play.
  const play = (next) => {
    if (next === playing) return
    const at = video.currentTime
    const going = !video.paused
    playing = next
    video.src = `${urls[next]}&switch=1`
    video.addEventListener(
      'loadedmetadata',
      () => {
        if (at > 0) video.currentTime = at
        if (going) video.play().catch(() => {})
      },
      { once: true },
    )
    watch()
  }

  // Auto, on the clip itself: a stall of 2.5 s (4 s at the start, or just
  // after a seek), two of half a second within 20 s, or coming in at under
  // half the speed it plays at for 1.5 s while waiting, and the lighter
  // version takes over (remembered a while, for clips as heavy).
  let timer = 0
  const watch = () => {
    window.clearInterval(timer)
    if (choice !== 'auto' || playing !== 'original') return
    let since = null
    let fresh = true
    let began = false
    let seekedAt = -Infinity
    let briefs = []
    let first = null
    video.onseeking = () => (seekedAt = performance.now())
    timer = window.setInterval(() => {
      const now = performance.now()
      const p = document.hidden || video.paused || video.ended ? 'idle' : video.readyState < 3 ? 'waiting' : 'playing'
      let gone = false
      if (p === 'waiting') {
        if (since === null) {
          since = now
          fresh = !began || now - seekedAt < 1500
          first = null
        }
        const ahead = aheadOf(video.buffered, video.currentTime)
        if (ahead > 0 && first === null) first = { at: now, ahead }
        gone =
          now - since >= (fresh ? 4000 : 2500) ||
          (first !== null && now - first.at >= 1500 && (ahead - first.ahead) / ((now - first.at) / 1000) < 0.5)
      } else {
        if (since !== null && p === 'playing' && !fresh && now - since >= 500) briefs.push(now)
        since = null
        if (p === 'playing') began = true
        briefs = briefs.filter((t) => now - t <= 20000)
        gone = briefs.length >= 2
      }
      if (!gone) return
      keep(SLOW, JSON.stringify({ kbps, at: Date.now() }))
      autoVersion = 'light'
      show()
      play('light')
    }, 250)
  }

  // How many seconds are in past `t`, in the stretch that has it.
  function aheadOf(b, t) {
    for (let i = 0; i < b.length; i++) if (b.start(i) <= t + 0.1 && t <= b.end(i)) return b.end(i) - t
    return 0
  }

  // Sound and no picture, or nothing at all: a codec this browser lacks.
  const failed = () => {
    if (playing !== 'original' || !playsOriginal) return
    playsOriginal = false
    show()
    play('light')
  }
  video.addEventListener('loadedmetadata', () => {
    if (video.videoWidth === 0) failed()
  })
  video.addEventListener('error', () => {
    const code = video.error && video.error.code
    if (code === 3 || code === 4) failed()
  })

  select.addEventListener('change', () => {
    choice = select.value
    keep(QUALITY, choice)
    show()
    play(version())
  })

  field.hidden = false
  show()
  const begin = () => {
    heard()
    if (version() !== playing) play(version())
    else watch()
  }
  if (video.currentSrc) begin()
  else video.addEventListener('loadstart', begin, { once: true })
})()
