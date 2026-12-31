# Songjar

A music player that keeps your songs on your own computer. Free, open source, no ads, no account.
Runs on Windows, macOS and Linux.

- **Search and save.** Songs come through [spotDL](https://github.com/spotDL/spotify-downloader) or the Internet Archive and are stored as ordinary audio files. You can switch sources on and off, and mods can add more.
- **Listen first.** Click a search result and it plays without being saved. Similar songs follow, and the plus in the play bar adds the song. The songs you see get ready while you read them, so they start right away. That takes about 0.4 MB per song. Anything longer than 10 minutes is left out.
- **Copy a Spotify playlist.** Paste the link to a public playlist or album, and Songjar finds its songs on YouTube Music. Spotify shows the first 100 songs without a login; for longer or private playlists, use a CSV file, for example from Exportify.
- **Playlists your way.** Any name, any colour, a built-in icon or your own picture. Drag songs to reorder them.
- **Works offline.** Every song you add is saved, unless you turn that off.
- **Suggestions made on your computer.** Three sliders decide how they are picked. The history is one text file you can read or delete.
- **New songs you’ll probably like.** Home shows songs you haven’t come across yet, and similar ones follow when your queue runs out. Songjar asks YouTube Music what is similar to a few songs you like, so YouTube Music learns which songs those are. You can switch this off in Settings.
- **Songs blend into each other.** The next one is loaded before the current one ends. Choose 0 to 12 seconds in Settings.
- **Mods.** Themes in CSS, extra pages, buttons and music sources in JavaScript. Settings has a button that makes a starter mod.
- **Cozy mode.** A lamp, and snow outside the window.

The first time it starts, Songjar fetches spotDL, yt-dlp, ffmpeg and Deno by itself (about 145 MB) and checks each against its published checksum. Nothing has to be installed by hand.

## Building it

Install [Rust](https://rustup.rs) and [Tauri's system packages](https://tauri.app/start/prerequisites/), then:

```
cd app
cargo run
cargo test
```

Set `SONGJAR_HOME` to a folder to keep that copy's songs and settings apart from your normal ones.

| Folder | What's in it |
| --- | --- |
| `app/src` | The Rust part: library, player, saving, suggestions, updates |
| `app/src/sources` | One file per music source. Add yours to the list in `mod.rs` |
| `app/ui` | The interface: plain HTML, CSS and JavaScript, no build step |
| `app/mod-template` | What "Make a mod" creates. Its README lists everything a mod can do |
| `site` | The website |

## Publishing it, once

Automatic updates need a signing key, so nobody else can send an update to your users.

1. Make the key: `cargo install tauri-cli --locked`, then `cargo tauri signer generate -w songjar.key`. Keep `songjar.key` and its password somewhere safe and never put them in the repository. If you lose them, installed copies can't update any more.
2. On GitHub, under Settings, Secrets and variables, Actions, add `TAURI_SIGNING_PRIVATE_KEY` (the contents of `songjar.key`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
3. In `app/tauri.conf.json`, under `plugins.updater`, set `pubkey` to the contents of `songjar.key.pub`. `endpoints` already points at this repository.
4. Make the repository public. Installed copies and the website's download buttons can't see the releases of a private one.

Every time Songjar opens it asks your GitHub repository for a newer version, then downloads, installs and opens it. Without internet it skips this.

After that, each release is: change `version` in `app/Cargo.toml`, commit, and push a tag with the same number, such as `v0.2.0`.

## The law

Songjar is a player. Saving audio from YouTube goes against YouTube's terms, and whether you may keep a copy of a song depends on where you live. Use it for music you have the right to download.

Not affiliated with Spotify, YouTube or spotDL. Songjar is under the [MIT licence](LICENSE). The bundled fonts, Albert Sans and Caprasimo, are under the SIL Open Font License.
