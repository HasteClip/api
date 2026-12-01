// The timeline's filmstrip, made in the browser: a second, silent copy of
// the video is stepped through, and a small picture kept at each time asked
// for. Seeking asks the server for only the bytes it needs, so it's quick.

/** The pictures at `times` in `src`, `height` px tall, each handed over
 *  with its place in `times` as soon as it's ready. Stops when `signal`
 *  does. */
export async function filmstrip(
  src: string,
  times: number[],
  height: number,
  signal: AbortSignal,
  onFrame: (i: number, pic: HTMLCanvasElement) => void,
): Promise<void> {
  if (!times.length) return
  const video = document.createElement('video')
  video.muted = true
  video.playsInline = true
  video.preload = 'auto'
  video.src = src
  const stop = () => {
    video.removeAttribute('src')
    video.load()
  }
  signal.addEventListener('abort', stop, { once: true })
  const once = (name: string) =>
    new Promise<void>((resolve, reject) => {
      const done = () => {
        video.removeEventListener(name, done)
        video.removeEventListener('error', fail)
        resolve()
      }
      const fail = () => {
        video.removeEventListener(name, done)
        video.removeEventListener('error', fail)
        reject(new Error('The video couldn’t be read'))
      }
      video.addEventListener(name, done)
      video.addEventListener('error', fail)
    })
  try {
    if (video.readyState < 1) await once('loadedmetadata')
    const aspect = video.videoWidth && video.videoHeight ? video.videoWidth / video.videoHeight : 16 / 9
    const h = Math.round(height * devicePixelRatio)
    const w = Math.round(h * aspect)
    for (let i = 0; i < times.length && !signal.aborted; i++) {
      video.currentTime = Math.min(Math.max(times[i], 0), Math.max(0, video.duration - 0.05))
      await once('seeked')
      if (signal.aborted) break
      const pic = document.createElement('canvas')
      pic.width = w
      pic.height = h
      pic.getContext('2d')?.drawImage(video, 0, 0, w, h)
      onFrame(i, pic)
    }
  } catch {
    // No filmstrip, then: the timeline works without it.
  } finally {
    signal.removeEventListener('abort', stop)
    stop()
  }
}
