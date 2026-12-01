// A game's icon, as the app shows it in the library: Discord's (through
// HasteClip's server, see `games.rs`), else a tile with the game's initials.
// Desktop's is a monitor, and clips in no folder ("Other") a folder.

import { FolderSimple, Monitor } from '@phosphor-icons/react'
import { useState } from 'react'

/** Games with no icon, so they aren't asked for again. */
const none = new Set<string>()

/** Two letters for a game with no picture: "Counter-Strike 2" is "C2". */
export function initials(name: string) {
  const words = name.split(/[\s\-_:]+/).filter(Boolean)
  const pick = words.length > 1 ? words[0][0] + words[words.length - 1][0] : name.slice(0, 2)
  return pick.toUpperCase()
}

export function GameIcon({ name, size = 22 }: { name: string | null; size?: number }) {
  const [failed, setFailed] = useState(() => (name ? none.has(name) : false))
  if (name === null) return <FolderSimple size={size - 4} weight="fill" />
  if (name === 'Desktop') return <Monitor size={size - 4} weight="fill" />
  if (failed)
    return (
      <span className="initials" style={{ width: size, height: size, fontSize: Math.round(size * 0.45) }}>
        {initials(name)}
      </span>
    )
  return (
    <img
      className="game-icon"
      src={`/api/games/${encodeURIComponent(name)}/icon`}
      width={size}
      height={size}
      alt=""
      loading="lazy"
      onError={() => {
        none.add(name)
        setFailed(true)
      }}
    />
  )
}
