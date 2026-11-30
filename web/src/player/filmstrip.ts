// The timeline's filmstrip, made in the browser: a second, silent copy of
// the video is stepped through, and a small picture kept at each step. Seeking
// asks the server for only the bytes it needs, so it's quick for a clip.

export type Frame = { t: number; pic: HTMLCanvasElement }

/** Pictures of `count` moments through `src` (`length` seconds long),
 *  `height` px tall, each handed over as it's ready. Stops when `signal`
 *  does. */
export async function filmstrip(
  src: string,
  length: number,
  count: number,
  height: number,
  signal: AbortSignal,
  onFrame: (f: Frame) => void,
): Promise<void> {
  if (!(length > 0) || count < 1) return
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
    const width = Math.round(height * aspect)
    for (let i = 0; i < count && !signal.aborted; i++) {
      const t = Math.min(length - 0.05, ((i + 0.5) * length) / count)
      video.currentTime = t
      await once('seeked')
      if (signal.aborted) break
      const pic = document.createElement('canvas')
      pic.width = width * devicePixelRatio
      pic.height = height * devicePixelRatio
      pic.getContext('2d')?.drawImage(video, 0, 0, pic.width, pic.height)
      onFrame({ t, pic })
    }
  } catch {
    // No filmstrip, then: the timeline works without it.
  } finally {
    signal.removeEventListener('abort', stop)
    stop()
  }
}
