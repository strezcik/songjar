//! Songs and playlists, kept in one SQLite file.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::{Mutex, MutexGuard}};

/// A search result. `source` + `key` is what a music source needs to fetch it again.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hit {
    pub source: String,
    pub key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub secs: u32,
    pub cover: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Song {
    pub id: i64,
    #[serde(flatten)]
    pub hit: Hit,
    pub path: Option<String>,
    pub added: i64,
    /** false for songs that were only listened to */ pub kept: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub icon: String,
    pub color: String,
    pub songs: Vec<i64>,
}

pub struct Library(Mutex<Connection>);

const COLS: &str = "id,source,key,title,artist,album,secs,cover,path,added,kept";
fn song(r: &Row) -> rusqlite::Result<Song> {
    Ok(Song {
        id: r.get(0)?,
        hit: Hit { source: r.get(1)?, key: r.get(2)?, title: r.get(3)?, artist: r.get(4)?, album: r.get(5)?, secs: r.get(6)?, cover: r.get(7)? },
        path: r.get(8)?,
        added: r.get(9)?,
        kept: r.get(10)?,
    })
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> { Self::init(Connection::open(path)?) }

    fn init(c: Connection) -> Result<Self> {
        c.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS songs(id INTEGER PRIMARY KEY, source TEXT NOT NULL, key TEXT NOT NULL, title TEXT NOT NULL,
               artist TEXT NOT NULL, album TEXT NOT NULL, secs INTEGER NOT NULL, cover TEXT NOT NULL, path TEXT, added INTEGER NOT NULL, UNIQUE(source,key));
             CREATE TABLE IF NOT EXISTS playlists(id INTEGER PRIMARY KEY, name TEXT NOT NULL, icon TEXT NOT NULL, color TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS entries(playlist INTEGER NOT NULL REFERENCES playlists ON DELETE CASCADE,
               song INTEGER NOT NULL REFERENCES songs ON DELETE CASCADE, pos INTEGER NOT NULL, PRIMARY KEY(playlist,song));",
        )?;
        // added in 0.2: songs from before that were all put there on purpose
        if c.prepare("SELECT kept FROM songs").is_err() { c.execute_batch("ALTER TABLE songs ADD COLUMN kept INTEGER NOT NULL DEFAULT 1")? }
        Ok(Self(Mutex::new(c)))
    }

    fn c(&self) -> MutexGuard<'_, Connection> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }

    /// The songs you added.
    pub fn songs(&self) -> Result<Vec<Song>> {
        Ok(self.c().prepare_cached(&format!("SELECT {COLS} FROM songs WHERE kept=1 ORDER BY added DESC, id DESC"))?.query_map([], song)?.collect::<Result<_, _>>()?)
    }

    /// Those, and everything you have come across.
    pub fn seen(&self) -> Result<Vec<Song>> {
        Ok(self.c().prepare_cached(&format!("SELECT {COLS} FROM songs"))?.query_map([], song)?.collect::<Result<_, _>>()?)
    }

    pub fn song(&self, id: i64) -> Result<Option<Song>> {
        Ok(self.c().query_row(&format!("SELECT {COLS} FROM songs WHERE id=?"), [id], song).optional()?)
    }

    /// Adds a song, or returns the one already there.
    pub fn add(&self, h: &Hit, path: Option<&str>) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO songs(source,key,title,artist,album,secs,cover,path,added) VALUES(?,?,?,?,?,?,?,?,unixepoch())
             ON CONFLICT(source,key) DO UPDATE SET path=COALESCE(excluded.path,path), added=CASE kept WHEN 1 THEN added ELSE excluded.added END, kept=1",
            params![h.source, h.key, h.title, h.artist, h.album, h.secs, h.cover, path],
        )?;
        Ok(c.query_row("SELECT id FROM songs WHERE source=? AND key=?", [&h.source, &h.key], |r| r.get(0))?)
    }

    /// Gives a song an id so it can be played, without adding it to your songs.
    pub fn hear(&self, h: &Hit) -> Result<Song> {
        let c = self.c();
        c.execute(
            "INSERT INTO songs(source,key,title,artist,album,secs,cover,added,kept) VALUES(?,?,?,?,?,?,?,unixepoch(),0) ON CONFLICT(source,key) DO NOTHING",
            params![h.source, h.key, h.title, h.artist, h.album, h.secs, h.cover],
        )?;
        Ok(c.query_row(&format!("SELECT {COLS} FROM songs WHERE source=? AND key=?"), [&h.source, &h.key], song)?)
    }

    /// Part of deleting the history: forgets songs that were only listened to.
    pub fn forget_heard(&self) -> Result<()> {
        self.c().execute("DELETE FROM songs WHERE kept=0", [])?;
        Ok(())
    }

    pub fn set_path(&self, id: i64, path: Option<&str>) -> Result<()> {
        self.c().execute("UPDATE songs SET path=? WHERE id=?", params![path, id])?;
        Ok(())
    }

    pub fn set_secs(&self, id: i64, secs: u32) -> Result<()> {
        self.c().execute("UPDATE songs SET secs=? WHERE id=?", params![secs, id])?;
        Ok(())
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM songs WHERE id=?", [id])?;
        Ok(())
    }

    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let c = self.c();
        let mut lists = c.prepare_cached("SELECT id,name,icon,color FROM playlists ORDER BY id")?
            .query_map([], |r| Ok(Playlist { id: r.get(0)?, name: r.get(1)?, icon: r.get(2)?, color: r.get(3)?, songs: vec![] }))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut q = c.prepare_cached("SELECT song FROM entries WHERE playlist=? ORDER BY pos")?;
        for l in &mut lists { l.songs = q.query_map([l.id], |r| r.get(0))?.collect::<Result<_, _>>()?; }
        Ok(lists)
    }

    pub fn playlist_new(&self, name: &str, icon: &str, color: &str) -> Result<i64> {
        let c = self.c();
        c.execute("INSERT INTO playlists(name,icon,color) VALUES(?,?,?)", [name, icon, color])?;
        Ok(c.last_insert_rowid())
    }

    pub fn playlist_edit(&self, id: i64, name: Option<&str>, icon: Option<&str>, color: Option<&str>) -> Result<()> {
        self.c().execute("UPDATE playlists SET name=COALESCE(?,name), icon=COALESCE(?,icon), color=COALESCE(?,color) WHERE id=?", params![name, icon, color, id])?;
        Ok(())
    }

    pub fn playlist_delete(&self, id: i64) -> Result<()> {
        self.c().execute("DELETE FROM playlists WHERE id=?", [id])?;
        Ok(())
    }

    /// Stores the full order of a playlist: used for adding, removing and dragging.
    pub fn playlist_set(&self, id: i64, songs: &[i64]) -> Result<()> {
        let mut c = self.c();
        let t = c.transaction()?;
        t.execute("DELETE FROM entries WHERE playlist=?", [id])?;
        for (i, s) in songs.iter().enumerate() {
            t.execute("INSERT OR IGNORE INTO entries(playlist,song,pos) VALUES(?,?,?)", params![id, s, i as i64])?;
        }
        t.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit(k: &str) -> Hit { Hit { source: "t".into(), key: k.into(), title: k.to_uppercase(), ..Default::default() } }

    #[test]
    fn opens_a_library_from_before_0_2() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE songs(id INTEGER PRIMARY KEY, source TEXT NOT NULL, key TEXT NOT NULL, title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL,
            secs INTEGER NOT NULL, cover TEXT NOT NULL, path TEXT, added INTEGER NOT NULL, UNIQUE(source,key)); INSERT INTO songs VALUES(7,'t','a','A','','',1,'','/a.mp3',5);").unwrap();
        let s = Library::init(c).unwrap().songs().unwrap();
        assert_eq!((s.len(), s[0].id, s[0].kept, s[0].path.as_deref()), (1, 7, true, Some("/a.mp3")));
    }
    #[test]
    fn songs_and_playlists() {
        let l = Library::init(Connection::open_in_memory().unwrap()).unwrap();
        let (a, b) = (l.add(&hit("a"), None).unwrap(), l.add(&hit("b"), Some("/b.mp3")).unwrap());
        assert_eq!(l.add(&hit("a"), None).unwrap(), a, "the same song is not added twice");
        l.add(&hit("b"), None).unwrap();
        assert_eq!(l.song(b).unwrap().unwrap().path.as_deref(), Some("/b.mp3"), "adding again keeps the saved file");

        let c = l.hear(&hit("c")).unwrap();
        assert!(!c.kept && l.songs().unwrap().len() == 2, "listening doesn't add a song");
        assert!(l.hear(&hit("a")).unwrap().kept, "listening doesn't take one away either");
        assert_eq!(l.add(&hit("c"), None).unwrap(), c.id);
        assert!(l.song(c.id).unwrap().unwrap().kept);
        l.remove(c.id).unwrap();

        let p = l.playlist_new("One", "disc", "#fff").unwrap();
        l.playlist_edit(p, Some("Two"), None, None).unwrap();
        l.playlist_set(p, &[b, a, b]).unwrap();
        let got = &l.playlists().unwrap()[0];
        assert_eq!((got.name.as_str(), got.icon.as_str(), &got.songs), ("Two", "disc", &vec![b, a]));

        l.remove(b).unwrap();
        assert_eq!(l.playlists().unwrap()[0].songs, vec![a], "a removed song leaves its playlists");
        l.playlist_delete(p).unwrap();
        assert_eq!(l.songs().unwrap().len(), 1, "deleting a playlist keeps its songs");
    }
}
