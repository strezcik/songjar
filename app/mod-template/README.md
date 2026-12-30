# Making a Songjar mod

A mod is this folder. Open Songjar, go to Settings, and switch your mod on.
Turn on "Reload mods when their files change" there too, and each save shows up right away.

| File | What it does |
| --- | --- |
| `mod.json` | Name, version, author and a one-line description |
| `theme.css` | Colours and any other CSS. Optional |
| `mod.js` | Code. Optional |

## What `songjar` offers

| Call | What it does |
| --- | --- |
| `songjar.songs()` | All songs: `{ id, title, artist, album, secs, saved }` |
| `songjar.playlists()` | All playlists: `{ id, name, songs }`, where `songs` holds song ids |
| `songjar.now()` | The song that is playing, or `null` |
| `songjar.play(id)`, `pause()`, `next()`, `previous()` | Controls playback |
| `songjar.addPage(name, draw)` | Adds a page. `draw(element)` runs each time it opens |
| `songjar.addSongButton(label, run)` | Adds a line to every song's menu. `run(song)` |
| `songjar.addSource({ name, search })` | Adds a place to search. See `mod.js` for what `search` returns |
| `songjar.on(event, run)` | `play`, `pause` and `finish`, each with the song |
| `songjar.fetchJson(url)` | Reads JSON from any https address |
| `songjar.toast(text)` | Shows a short message |

## Sharing it

Zip the folder or put it on GitHub. To install a mod, put its folder in the mods folder
(Settings, "Open mods folder"). Mods can do whatever Songjar itself can do, so only install ones you trust.
