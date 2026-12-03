use std::path::Path;

use rusqlite::{Connection, Result, params};
use std::collections::HashMap;

use crate::{AlbumStats, Artist, ArtistHistoryStats, ArtistStats, BucketPoint, Song, SongHistoryStats};
use crate::time_of_scope::TimeOfScope;

use chrono::{self, Duration, Local, NaiveDate};

pub struct StatsStore {
    conn: rusqlite::Connection,
}

const CURRENT_DB_VERSION: i32 = 13;
impl StatsStore {
    pub fn new(app_dir: &Path) -> rusqlite::Result<Self> {
        // let conn = Connection::open_in_memory()?;
        let conn = Connection::open(app_dir)?;

        let version: i32 = conn.query_row(
            "PRAGMA user_version;",
            [],
            |row| row.get(0),
        )?;

        if version < CURRENT_DB_VERSION {
            log::warn!("Upgrading database from version {} to {}", version, CURRENT_DB_VERSION);
            // destructive reset (early stage)
            // StatsStore::reset_database(&conn)?;
            // StatsStore::recreate_database(&conn)?;
            /*
                ALTER TABLE songs ADD COLUMN ignored INTEGER DEFAULT 0;
                ALTER TABLE artists ADD COLUMN ignored INTEGER DEFAULT 0;
                // So, I can add WHERE ignored = 0 in queries and ignore songs or artists chosen by the user
             */
            if version < 7 {
                StatsStore::recreate_database(&conn)?;
                log::warn!("Upgraded/created to v7");
            }
            if version < 9 {
                StatsStore::apply9changes(&conn)?;
                log::warn!("Upgraded to v9");
            }
            if version < 10 {
                StatsStore::apply10changes(&conn)?;
                log::warn!("Upgraded to v10");
            }
            if version < 11 {
                StatsStore::apply11changes(&conn)?;
                log::warn!("Upgraded to v11");
            }
            if version < 12 {
                StatsStore::apply12changes(&conn)?;
                log::warn!("Upgraded to v12");
            }
            if version < 13 {
                StatsStore::apply13changes(&conn)?;
                log::warn!("Upgraded to v13: reset cached music genres");
            }
            conn.execute(
                &format!("PRAGMA user_version = {};", CURRENT_DB_VERSION),
                [],
            )?;
        } else {
            /* conn.execute_batch("
                reindex idx_artists_name;
                reindex idx_song_artists_song;
                reindex idx_song_artists_artist;
            ")?; */
            log::warn!("Database version {} is up to date", version);
        }

        conn.execute_batch("
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA wal_checkpoint(TRUNCATE);
        ")?;

        Ok(StatsStore { conn })
    }

    #[allow(dead_code)]
    fn reset_database(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute("DROP TABLE IF EXISTS song;", [])?;
        conn.execute("DROP TABLE IF EXISTS songs;", [])?;
        conn.execute("DROP TABLE IF EXISTS artists;", [])?;
        conn.execute("DROP TABLE IF EXISTS song_artists;", [])?;
        Ok(())
    }

    fn recreate_database(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            r#"CREATE TABLE songs (
                    id INTEGER PRIMARY KEY,
                    hash TEXT UNIQUE NOT NULL,
                    title TEXT NOT NULL,
                    album TEXT NOT NULL,
                    length INTEGER NOT NULL,
                    genre TEXT
                );

                CREATE TABLE artists (
                    id INTEGER PRIMARY KEY,
                    name TEXT UNIQUE NOT NULL
                );

                CREATE TABLE song_artists (
                    song_id INTEGER NOT NULL,
                    artist_id INTEGER NOT NULL,
                    UNIQUE(song_id, artist_id)
                );

                CREATE TABLE listening_days (
                    song_id INTEGER NOT NULL,
                    day DATE NOT NULL,
                    seconds INTEGER NOT NULL,
                    PRIMARY KEY (song_id, day),
                    FOREIGN KEY (song_id) REFERENCES songs(id)
                );
                
                CREATE INDEX idx_artists_name ON artists(name);
                CREATE INDEX idx_song_artists_song ON song_artists(song_id);
                CREATE INDEX idx_song_artists_artist ON song_artists(artist_id);
            "#
        )?;
        Ok(())
    }

    fn apply9changes(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch("
            ALTER TABLE listening_days ADD COLUMN cumulative_seconds INTEGER DEFAULT 0;

            CREATE INDEX IF NOT EXISTS idx_listening_days_query 
            ON listening_days (song_id, day DESC);

            -- Update existing rows
            UPDATE listening_days AS ld
            SET cumulative_seconds = (
                SELECT SUM(seconds)
                FROM listening_days AS inner_ld
                WHERE inner_ld.song_id = ld.song_id 
                AND inner_ld.day <= ld.day
            );
        ")?;
        Ok(())
    }

    fn apply10changes(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(r#"
            CREATE TABLE lyrics (
                song_id INTEGER PRIMARY KEY,
                content TEXT NOT NULL,
                is_synced BOOLEAN,
                last_updated DATETIME DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(song_id) REFERENCES songs(id) ON DELETE CASCADE
            );
        "#)?;
        Ok(())
    }

    fn apply11changes(conn: &Connection) -> rusqlite::Result<()> {
        let has_genre: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('songs') WHERE name = 'genre'",
            [],
            |row| row.get(0),
        )?;
        if has_genre == 0 {
            conn.execute("ALTER TABLE songs ADD COLUMN genre TEXT", [])?;
        }
        Ok(())
    }

    fn apply12changes(conn: &Connection) -> rusqlite::Result<()> {
        // Cleanup legacy artistless songs (orphans)
        conn.execute_batch(r#"
            DELETE FROM listening_days
            WHERE song_id IN (
                SELECT s.id
                FROM songs s
                LEFT JOIN song_artists sa ON sa.song_id = s.id
                WHERE sa.song_id IS NULL
            );

            DELETE FROM lyrics
            WHERE song_id IN (
                SELECT s.id
                FROM songs s
                LEFT JOIN song_artists sa ON sa.song_id = s.id
                WHERE sa.song_id IS NULL
            );

            DELETE FROM song_artists
            WHERE song_id IN (
                SELECT s.id
                FROM songs s
                LEFT JOIN song_artists sa ON sa.song_id = s.id
                WHERE sa.song_id IS NULL
            );

            DELETE FROM songs
            WHERE id NOT IN (SELECT DISTINCT song_id FROM song_artists);

            DELETE FROM artists
            WHERE name IS NULL OR trim(name) = ''
               OR id NOT IN (SELECT DISTINCT artist_id FROM song_artists);
        "#)?;
        Ok(())
    }

    fn apply13changes(conn: &Connection) -> rusqlite::Result<()> {
        // One-time migration: Clear existing genre values
        conn.execute("UPDATE songs SET genre = NULL WHERE 1 = 1", [])?;
        Ok(())
    }

    pub fn set_song_genre(&mut self, song_id: i32, genre: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE songs SET genre = ?1 WHERE id = ?2",
            params![genre, song_id],
        )?;
        Ok(())
    }

    pub fn get_songs_without_genre(&self, limit: i32) -> Result<Vec<Song>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT s.id, s.hash, s.title, s.album, s.length
            FROM songs s
            WHERE s.genre IS NULL
            ORDER BY RANDOM()
            LIMIT ?
            "#,
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok(Song {
                id: Some(row.get(0)?),
                hash: row.get(1)?,
                title: row.get(2)?,
                album: row.get(3)?,
                length: row.get(4)?,
                artists: None,
                listened_time: 0.0,
                genre: None,
            })
        })?;

        let mut songs = Vec::new();
        for song in rows {
            let mut song = song?;
            let mut artist_stmt = self.conn.prepare(
                r#"
                SELECT a.id, a.name
                FROM artists a
                JOIN song_artists sa ON sa.artist_id = a.id
                WHERE sa.song_id = ?
                ORDER BY a.name
                "#,
            )?;
            let artists = artist_stmt.query_map([song.id.unwrap_or(0)], |row| {
                Ok(Artist {
                    id: Some(row.get(0)?),
                    name: row.get(1)?,
                })
            })?;
            let artists = artists.collect::<Result<Vec<_>>>()?;
            song.artists = (!artists.is_empty()).then_some(artists);
            songs.push(song);
        }
        Ok(songs)
    }

    pub fn get_lyrics_by_song_id(&self, song_id: i32) -> Result<(String, bool)> {
        let lyrics: (String, bool) = self.conn.query_row("
            SELECT
                l.content,
                l.is_synced
            FROM lyrics l
            where l.song_id = ?
        ", [song_id], |row| Ok((row.get(0)?, row.get(1)?)) )?;
        Ok(lyrics)
    }

    pub fn insert_lyrics(& mut self, songid: i32, lyrics: String, synced: bool) -> Result<(), rusqlite::Error> {
        let tx = self.conn.transaction()?;

        tx.execute(
            r#"
                INSERT INTO lyrics (song_id, content, is_synced)
                values (?1, ?2, ?3)
                ON CONFLICT(song_id) DO NOTHING
            "#,
            params![ songid, lyrics, synced],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_artist_by_id(&mut self, artist_id: i32) -> Result<bool, rusqlite::Error> {
        let tx = self.conn.transaction()?;

        let song_ids = {
            let mut stmt = tx.prepare(
                "SELECT song_id FROM song_artists WHERE artist_id = ?",
            )?;
            let rows = stmt.query_map([artist_id], |row| row.get::<_, i32>(0))?;
            rows.collect::<Result<Vec<_>>>()?
        };

        for song_id in song_ids {
            tx.execute("DELETE FROM listening_days WHERE song_id = ?", [song_id])?;
            tx.execute("DELETE FROM lyrics WHERE song_id = ?", [song_id])?;
            tx.execute("DELETE FROM song_artists WHERE song_id = ?", [song_id])?;
            tx.execute("DELETE FROM songs WHERE id = ?", [song_id])?;
        }

        let deleted = tx.execute("DELETE FROM artists WHERE id = ?", [artist_id])? > 0;
        tx.commit()?;
        Ok(deleted)
    }

    pub fn delete_song_by_id(&mut self, song_id: i32) -> Result<bool, rusqlite::Error> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM listening_days WHERE song_id = ?", [song_id])?;
        tx.execute("DELETE FROM lyrics WHERE song_id = ?", [song_id])?;
        tx.execute("DELETE FROM song_artists WHERE song_id = ?", [song_id])?;
        let deleted = tx.execute("DELETE FROM songs WHERE id = ?", [song_id])? > 0;
        tx.commit()?;
        Ok(deleted)
    }

    pub fn get_song_by_id(&self, id: i32) -> Result<Option<Song>> {
        self.get_song_by("", id)
    }
    pub fn get_song_by_hash(&self, hash: &str) -> Result<Option<Song>> {
        self.get_song_by(hash, 0)
    }
    pub fn get_song_by(&self, hash: &str, id: i32) -> Result<Option<Song>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT
                s.id,
                s.hash,
                s.title,
                s.album,
                s.length,
                s.genre,
                -- s.listened_time,
                a.id,
                a.name
            FROM songs s
            LEFT JOIN song_artists sa ON sa.song_id = s.id
            LEFT JOIN artists a ON a.id = sa.artist_id
            WHERE s.hash = ? or s.id = ?
            ORDER BY a.name
            "#
        )?;

        let mut rows = stmt.query(params![hash, id])?;

        let mut song: Option<Song> = None;
        let mut artists: Vec<Artist> = Vec::new();

        while let Some(row) = rows.next()? {
            if song.is_none() {
                song = Some(Song {
                    id: Some(row.get(0)?),
                    hash: row.get(1)?,
                    title: row.get(2)?,
                    album: row.get(3)?,
                    length: row.get(4)?,
                    listened_time: 0.0,
                    artists: None,
                    genre: row.get(5)?,
                });
            }

            let artist_id: Option<i32> = row.get(6)?;
            let artist_name: Option<String> = row.get(7)?;

            if let (Some(id), Some(name)) = (artist_id, artist_name) {
                let name = name.trim();
                if !name.is_empty() {
                    artists.push(Artist {
                        id: Some(id),
                        name: name.to_string(),
                    });
                }
            }
        }

        if let Some(mut s) = song {
            if !artists.is_empty() {
                s.artists = Some(artists);
            }
            Ok(Some(s))
        } else {
            Ok(None)
        }
    }

    pub fn insert_song(& mut self, song: &Song) -> Result<Song> {
        let artists = song.artists.as_ref().map(|artists| {
            let mut names: Vec<String> = Vec::new();
            for artist in artists {
                let name = artist.name.trim();
                if !name.is_empty() && !names.iter().any(|existing| existing.eq_ignore_ascii_case(name)) {
                    names.push(name.to_string());
                }
            }
            names
        }).unwrap_or_default();

        if artists.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "A song must have at least one non-empty artist".to_string(),
            ));
        }

        let tx = self.conn.transaction()?;

        // Insert song
        tx.execute(
            r#"
            INSERT INTO songs (hash, title, album, length)
            VALUES (?, ?, ?, ?)
            "#,
            params![
                song.hash,
                song.title,
                song.album,
                song.length
            ],
        )?;

        let song_id = tx.last_insert_rowid() as i32;

        // Insert artists (if any) and collect IDs
        let mut artists_with_id = Vec::new();

        for artist_name in artists {
            // Insert artist if missing
            tx.execute(
                r#"
                INSERT INTO artists (name)
                VALUES (?)
                ON CONFLICT(name) DO NOTHING
                "#,
                params![artist_name],
            )?;

            // Retrieve artist id
            let artist_id: i32 = tx.query_row(
                r#"
                SELECT id FROM artists WHERE name = ?
                "#,
                params![artist_name],
                |row| row.get(0),
            )?;

            // Insert association
            tx.execute(
                r#"
                INSERT INTO song_artists (song_id, artist_id)
                VALUES (?, ?)
                ON CONFLICT DO NOTHING
                "#,
                params![song_id, artist_id],
            )?;

            artists_with_id.push(Artist {
                id: Some(artist_id),
                name: artist_name,
            });
        }

        tx.commit()?;

        // Return fully hydrated Song
        Ok(Song {
            id: Some(song_id),
            hash: song.hash.clone(),
            title: song.title.clone(),
            album: song.album.clone(),
            length: song.length,
            listened_time: 0.0,
            genre: song.genre.clone(),
            artists: if artists_with_id.is_empty() {
                None
            } else {
                Some(artists_with_id)
            },
        })
    }

    pub fn increase_time(& mut self, songid: i32, time: f64) -> Result<(), rusqlite::Error> {
        let tx = self.conn.transaction()?;

        tx.execute(
            r#"
                INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds)
                SELECT 
                    ?1, 
                    ?2, 
                    ?3, 
                    ?3 + COALESCE((
                        SELECT cumulative_seconds 
                        FROM listening_days 
                        WHERE song_id = ?1 AND day < ?2 
                        ORDER BY day DESC LIMIT 1
                    ), 0)
                ON CONFLICT(song_id, day) DO UPDATE SET 
                    seconds = listening_days.seconds + excluded.seconds,
                    cumulative_seconds = listening_days.cumulative_seconds + excluded.seconds;
            "#,
            params![ songid, chrono::Utc::now().format("%Y-%m-%d").to_string(), time ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn fix_song_length(& mut self, songid: i32, length: i32) -> Result<(), rusqlite::Error> {
        let tx = self.conn.transaction()?;

        tx.execute(
            r#"
                UPDATE songs SET length = ? where id = ?
            "#,
            params![ length, songid ],
        )?;
        log::info!("Updating length {length} for song {songid}");
        tx.commit()?;
        Ok(())
    }

    pub fn get_first_date(& self) -> Result<String, rusqlite::Error> {
        let date: String = self.conn.query_row(
            "SELECT COALESCE(MIN(day), date('now')) FROM listening_days;",
            [],
            |row| row.get(0),
        )?;
        Ok(date)
    }

    pub fn get_top_songs(&self, from: i32, limit: i32) -> Result<Vec<Song>> {
        let to = 0;

        let mut stmt = self.conn.prepare(
            &format!("
            WITH top_songs AS (
                SELECT
                    song_id,
                    SUM(seconds) AS listened_time
                FROM listening_days
                WHERE day >= date('now', '{from} days', 'localtime')
                AND day <= date('now', '{to} days', 'localtime')
                GROUP BY song_id
                ORDER BY listened_time DESC
                LIMIT {limit}
            )
            SELECT
                s.id,
                s.hash,
                s.title,
                s.album,
                s.length,
                s.genre,
                ts.listened_time,
                a.id AS artist_id,
                a.name AS artist_name
            FROM top_songs ts
            JOIN songs s ON ts.song_id = s.id
            LEFT JOIN song_artists sa ON sa.song_id = s.id
            LEFT JOIN artists a ON a.id = sa.artist_id
            ORDER BY
                ts.listened_time DESC,
                a.name ASC;
            ")
        )?;

        /*
        Something like that for collapse multiple songs with same title and artist (but different album)
        SELECT
        s.title,
        GROUP_CONCAT(DISTINCT a.name) AS artists,
        SUM(ld.seconds) AS total_seconds
        FROM listening_days ld
        JOIN songs s ON ld.song_id = s.id
        JOIN song_artists sa ON sa.song_id = s.id
        JOIN artists a ON a.id = sa.artist_id
        GROUP BY lower(s.title), sa.artist_id;
         */

        let mut rows = stmt.query([])?;

        let mut songs: Vec<Song> = Vec::new();
        let mut index: HashMap<i32, usize> = HashMap::new();

        while let Some(row) = rows.next()? {
            let song_id: i32 = row.get(0)?;

            let song_pos = if let Some(&pos) = index.get(&song_id) {
                pos
            } else {
                let song = Song {
                    id: Some(song_id),
                    hash: row.get(1)?,
                    title: row.get(2)?,
                    album: row.get(3)?,
                    length: row.get(4)?,
                    listened_time: row.get(6)?,
                    artists: Some(Vec::new()),
                    genre: row.get(5)?,
                };
                songs.push(song);
                let pos = songs.len() - 1;
                index.insert(song_id, pos);
                pos
            };

            // Artist may be NULL (LEFT JOIN). Columns 7 and 8 are artist_id/name.
            let artist_id: Option<i32> = row.get(7)?;
            let artist_name: Option<String> = row.get(8)?;
            if let (Some(id), Some(name)) = (artist_id, artist_name) {
                let name = name.trim();
                if !name.is_empty() {
                    songs[song_pos].artists.as_mut().unwrap().push(Artist {
                        id: Some(id),
                        name: name.to_string(),
                    });
                }
            }
        }

        Ok(songs)
    }


    pub fn get_top_artists(&self, from: i32, limit: i32) -> Vec<ArtistStats> {
        let _time = TimeOfScope::new("get_top_artists");
        let to = 0;

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
            SELECT
                a.id,
                a.name,
                SUM(d.listened_time) AS total_listened_time
            FROM (
                SELECT song_id, SUM(seconds) AS listened_time
                FROM listening_days
                WHERE day >= date('now', '{from} days', 'localtime') and day <= date('now', '{to} days', 'localtime')
                GROUP BY song_id
            ) d
            JOIN songs s         ON s.id = d.song_id
            JOIN song_artists sa ON sa.song_id = s.id
            JOIN artists a       ON a.id = sa.artist_id
            GROUP BY a.id, a.name
            ORDER BY total_listened_time DESC
            LIMIT 0,{limit}
        ")).expect("prepare ko");
        let songs = stmt.query_map([], |row| {
            Ok(ArtistStats {
                id: Some(row.get(0).expect("Artist id in query")),
                name: row.get(1).expect("Artist in query"),
                listened_time: row.get(2).expect("sum_time in query")
            })
        });

        if let Ok(songs) = songs {
            for song in songs {
                if let Ok(s) = song {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_top_albums(&self, from: i32, limit: i32) -> Vec<AlbumStats> {
        let to = 0;

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
            WITH song_time AS (
                SELECT
                    song_id,
                    SUM(seconds) AS listened_time
                FROM listening_days
                WHERE day >= date('now', '{from} days', 'localtime')
                AND day <= date('now', '{to} days', 'localtime')
                GROUP BY song_id
            ),
            album_time AS (
                SELECT
                    lower(s.album) AS album_key,
                    s.album AS album,
                    SUM(st.listened_time) AS total_seconds
                FROM song_time st
                JOIN songs s ON s.id = st.song_id
                WHERE s.album IS NOT NULL AND s.album != ''
                GROUP BY album_key
            )
            SELECT
                at.album,
                GROUP_CONCAT(DISTINCT a.name) AS artists,
                at.total_seconds
            FROM album_time at
            JOIN songs s ON lower(s.album) = at.album_key
            JOIN song_artists sa ON sa.song_id = s.id
            JOIN artists a ON a.id = sa.artist_id
            GROUP BY at.album, at.total_seconds
            ORDER BY at.total_seconds DESC
            LIMIT 0,{limit}
        ")).expect("select_top_albumns prepare ko");
        let albums = stmt.query_map([], |row| {
            Ok(AlbumStats {
                name: row.get(0).expect("Album in query"),
                artists: row.get(1).expect("Artists in query"),
                listened_time: row.get(2).expect("sum_time in query")
            })
        });

        if let Ok(albums) = albums {
            for album in albums {
                if let Ok(s) = album {
                    results.push(s);
                }
            }
        }
        results
    }

    // Returns top genres based on listened time, aggregated by genre
    // Reuse AlbumStats struct for simplicity, even though it doesn't represent an album
    pub fn get_top_genres(&self, from: i32, limit: i32) -> Vec<AlbumStats> {
        let _time = TimeOfScope::new("get_top_genres");
        let to = 0;

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
            SELECT
                s.genre,
                SUM(d.listened_time) AS total_listened_time
            FROM (
                SELECT song_id, SUM(seconds) AS listened_time
                FROM listening_days
                WHERE day >= date('now', '{from} days', 'localtime') and day <= date('now', '{to} days', 'localtime')
                GROUP BY song_id
            ) d
            JOIN songs s ON s.id = d.song_id
            GROUP BY s.genre
            ORDER BY total_listened_time DESC
            LIMIT 0,{limit}
        ")).expect("prepare ko");
        let genres = stmt.query_map([], |row| {
            Ok(AlbumStats {
                name: row.get(0).unwrap_or("Unknown".to_string()),
                artists: String::new(),
                listened_time: row.get(1).expect("sum_time in query")
            })
        });

        if let Ok(genres) = genres {
            for genre in genres {
                if let Ok(s) = genre {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_songs_history(&self, from: i32, to: i32, limit: i32, step: i32) -> Vec<SongHistoryStats> {
        let anchor = "1970-01-01"; // Per bucket alignment

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
            WITH bucketed AS (
                SELECT
                    date(
                        day,
                        '-' || ((julianday(day) - julianday('{anchor}')) % {step}) || ' days'
                    ) AS bucket,
                    song_id,
                    SUM(seconds) AS listened_time
                FROM listening_days
                WHERE day BETWEEN date('now', '{from} days', 'localtime')
                            AND date('now', '{to} days', 'localtime')
                GROUP BY bucket, song_id
            ),
            ranked AS (
                SELECT
                    bucket,
                    song_id,
                    listened_time,
                    ROW_NUMBER() OVER (
                        PARTITION BY bucket
                        ORDER BY listened_time DESC
                    ) AS rnk
                FROM bucketed
            )
            SELECT
                bucket,
                song_id,
                listened_time
            FROM ranked
            WHERE rnk <= {limit}
            ORDER BY bucket ASC, listened_time DESC;

        ")).expect("prepare ko");
        let songs = stmt.query_map([], |row| {
            Ok(SongHistoryStats {
                date: row.get(0).expect("Date in query"),
                songid: row.get(1).expect("SongId in query"),
                listened_time: row.get(2).expect("listened_time in query")
            })
        });

        if let Ok(songs) = songs {
            for song in songs {
                if let Ok(s) = song {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_artists_history(&self, from: i32, to: i32, limit: i32, step: i32) -> Vec<ArtistHistoryStats> {
        let anchor = "1970-01-01"; // Per bucket alignment

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
WITH bucketed AS (
    SELECT
        date(
            ld.day,
            '-' || ((julianday(ld.day) - julianday('{anchor}')) % {step}) || ' days'
        ) AS bucket,
        sa.artist_id,
        SUM(ld.seconds) AS listened_time
    FROM listening_days ld
    JOIN song_artists sa ON ld.song_id = sa.song_id
    WHERE ld.day BETWEEN date('now', '{from} days', 'localtime')
                 AND date('now', '{to} days', 'localtime')
    GROUP BY bucket, sa.artist_id
),
ranked AS (
    SELECT
        bucket,
        artist_id,
        listened_time,
        ROW_NUMBER() OVER (
            PARTITION BY bucket
            ORDER BY listened_time DESC
        ) AS rnk
    FROM bucketed
)
SELECT
    r.bucket,
    r.artist_id,
    a.name AS artist_name,
    r.listened_time
FROM ranked r
JOIN artists a ON r.artist_id = a.id
WHERE r.rnk <= {limit}
ORDER BY r.bucket ASC, r.listened_time DESC;
        ")).expect("prepare ko");
        let artists = stmt.query_map([], |row| {
            Ok(ArtistHistoryStats {
                date: row.get(0).expect("Date in query"),
                artistid: row.get(1).expect("ArtistId in query"),
                artistname: row.get(2).expect("ArtistName in query"),
                listened_time: row.get(3).expect("listened_time in query")
            })
        });

        if let Ok(artists_iter) = artists {
            results.extend(artists_iter.flatten());
        }
        results
    }

    pub fn get_songs_history_cumulative(&self, from: i32, to: i32, limit: i32, step: i32) -> Vec<SongHistoryStats> {
        let anchor = "1970-01-01"; // Per bucket alignment
        let only_active = false;

        let active_filter = if only_active {
            "AND song_id IN (SELECT song_id FROM listening_days WHERE day >= date('now', '{from} days'))"
        } else {
            ""
        };

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
            WITH RECURSIVE 
                time_grid AS (
                    SELECT date('{anchor}') AS bucket_start
                    UNION ALL
                    SELECT date(bucket_start, '+{step} days')
                    FROM time_grid
                    WHERE bucket_start < date('now', '{to} days', 'localtime')
                ),

                relevant_songs AS (
                    SELECT DISTINCT song_id 
                    FROM listening_days 
                    WHERE day <= date('now', '{to} days', 'localtime') {active_filter}
                ),

                raw_cumulative AS (
                    SELECT 
                        tg.bucket_start AS bucket,
                        s.song_id,
                        (
                            SELECT cumulative_seconds 
                            FROM listening_days ld 
                            WHERE ld.song_id = s.song_id 
                            AND ld.day < date(tg.bucket_start, '+{step} days')
                            ORDER BY ld.day DESC 
                            LIMIT 1
                        ) AS total_time
                    FROM time_grid tg
                    CROSS JOIN relevant_songs s
                    WHERE tg.bucket_start BETWEEN date('now', '{from} days', 'localtime') 
                                            AND date('now', '{to} days', 'localtime')
                ),

                ranked AS (
                    SELECT 
                        bucket,
                        song_id,
                        COALESCE(total_time, 0) AS total_time,
                        ROW_NUMBER() OVER (
                            PARTITION BY bucket 
                            ORDER BY COALESCE(total_time, 0) DESC
                        ) AS rnk
                    FROM raw_cumulative
                )

                SELECT 
                bucket,
                song_id,
                total_time
            FROM ranked
            WHERE rnk <= {limit} AND total_time > 0
            ORDER BY bucket ASC, total_time DESC;
        ")).expect("prepare ko");
        let songs = stmt.query_map([], |row| {
            Ok(SongHistoryStats {
                date: row.get(0).expect("Date in query"),
                songid: row.get(1).expect("SongId in query"),
                listened_time: row.get(2).expect("listened_time in query")
            })
        });

        if let Ok(songs) = songs {
            for song in songs {
                if let Ok(s) = song {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_artists_history_cumulative(&self, from: i32, to: i32, limit: i32, step: i32) -> Vec<ArtistHistoryStats> {
        let _time = TimeOfScope::new("get_artist_history_cumulative");
        let anchor = "1970-01-01"; // Per bucket alignment
        let only_active = false;

        let active_filter = if only_active {
            "AND song_id IN (SELECT song_id FROM listening_days WHERE day >= date('now', '{from} days'))"
        } else {
            ""
        };

        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!("
WITH RECURSIVE 

    time_grid AS (
        SELECT date('{anchor}') AS bucket_start
        UNION ALL
        SELECT date(bucket_start, '+{step} days')
        FROM time_grid
        WHERE bucket_start < date('now', '{to} days', 'localtime')
    ),

    relevant_artists AS (
        SELECT DISTINCT sa.artist_id 
        FROM song_artists sa
        JOIN listening_days ld ON sa.song_id = ld.song_id
        WHERE ld.day <= date('now', '{to} days', 'localtime') {active_filter}
    ),

    artist_data AS (
        SELECT 
            tg.bucket_start AS bucket,
            ra.artist_id,
            (
                SELECT SUM(last_song_totals.max_cum)
                FROM (
                    SELECT MAX(ld.cumulative_seconds) as max_cum
                    FROM listening_days ld
                    JOIN song_artists sa ON ld.song_id = sa.song_id
                    WHERE sa.artist_id = ra.artist_id
                      AND ld.day < date(tg.bucket_start, '+{step} days')
                    GROUP BY ld.song_id
                ) AS last_song_totals
            ) AS total_time
        FROM time_grid tg
        CROSS JOIN relevant_artists ra
        WHERE tg.bucket_start BETWEEN date('now', '{from} days', 'localtime') 
                                 AND date('now', '{to} days', 'localtime')
    ),

    ranked AS (
        SELECT 
            ad.bucket,
            ad.artist_id,
            a.name AS artist_name,
            COALESCE(ad.total_time, 0) AS total_time,
            ROW_NUMBER() OVER (
                PARTITION BY ad.bucket 
                ORDER BY COALESCE(ad.total_time, 0) DESC
            ) AS rnk
        FROM artist_data ad
        JOIN artists a ON ad.artist_id = a.id
    )

SELECT 
    bucket,
    artist_id,
    artist_name,
    total_time
FROM ranked
WHERE rnk <= {limit} AND total_time > 0
ORDER BY bucket ASC, total_time DESC;
        ")).expect("prepare ko");
        let artists = stmt.query_map([], |row| {
            Ok(ArtistHistoryStats {
                date: row.get(0).expect("Date in query"),
                artistid: row.get(1).expect("ArtistId in query"),
                artistname: row.get(2).expect("ArtistName in query"),
                listened_time: row.get(3).expect("listened_time in query")
            })
        });

        if let Ok(artists) = artists {
            for artist in artists {
                if let Ok(s) = artist {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_artist_buckets(&self, artist: i32, _from: i32, total_buckets: i32, bucket_size: i32) -> Vec<BucketPoint> {
        let _time = TimeOfScope::new("get_artist_buckets");
        let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!(r"
WITH RECURSIVE
params AS (
    SELECT 
        (SELECT MAX(day) FROM listening_days) AS ref_date
),
-- Generate all buckets (including an extra bucket for cumulative differences)
buckets(bucket_index) AS (
    SELECT 0
    UNION ALL
    SELECT bucket_index + 1 FROM buckets, params 
    WHERE bucket_index < {total_buckets}
),
-- Compute bound dates for each bucket
bucket_bounds AS (
    SELECT 
        b.bucket_index,
        date(p.ref_date, '-' || (b.bucket_index * {bucket_size}) || ' days') AS bound_date
    FROM buckets b
    CROSS JOIN params p
),
artist_songs AS (
    SELECT DISTINCT sa.song_id
    FROM song_artists sa
    WHERE sa.artist_id = {artist}
),
-- Find last record for each song and each bucket
latest_song_records AS (
    SELECT 
        bb.bucket_index,
        bb.bound_date,
        asng.song_id,
        MAX(ld.day) AS max_day
    FROM bucket_bounds bb
    CROSS JOIN artist_songs asng
    JOIN listening_days ld ON ld.song_id = asng.song_id AND ld.day <= bb.bound_date
    GROUP BY bb.bucket_index, bb.bound_date, asng.song_id
),
-- Sum cumulative times
bound_totals AS (
    SELECT 
        bb.bucket_index,
        bb.bound_date,
        COALESCE(SUM(ld.cumulative_seconds), 0) AS cumulative_at_bound
    FROM bucket_bounds bb
    LEFT JOIN latest_song_records lsr ON bb.bucket_index = lsr.bucket_index
    LEFT JOIN listening_days ld ON ld.song_id = lsr.song_id AND ld.day = lsr.max_day
    GROUP BY bb.bucket_index, bb.bound_date
)

SELECT 
    bt.bucket_index,
    date(bt.bound_date, '+' || {bucket_size} || ' days') AS bucket_start_date,
    bt.bound_date AS bucket_end_date,
    bt.cumulative_at_bound AS cumulative_end,
    bt.cumulative_at_bound - LEAD(bt.cumulative_at_bound, 1, 0) OVER (ORDER BY bt.bucket_index ASC) AS delta_seconds
FROM bound_totals bt
WHERE bt.bucket_index < {total_buckets}
ORDER BY bt.bucket_index ASC;
        ")).expect("prepare ko");
        let points = stmt.query_map([], |row| {
            Ok(BucketPoint { 
                index: 0,
                date_start: row.get(1).expect("Date_start in query"),
                date_end: row.get(2).expect("Date_end in query"),
                cumulative_time: row.get(3).expect("cumulative_time in query"),
                point_time: row.get(4).expect("point_time in query")
            })
        });

        if let Ok(points) = points {
            for point in points {
                if let Ok(s) = point {
                    results.push(s);
                }
            }
        }
        results
    }

    pub fn get_artist_buckets1(&self, artist: i32, from: i32, total_buckets: i32, bucket_size: i32) -> Vec<BucketPoint> {
        let _time = TimeOfScope::new(format!("get_artist_buckets1 (id {artist})"));
        let to = from;
        let from = to - total_buckets * bucket_size;
        // let mut results = Vec::new();
        let mut stmt = self.conn.prepare(&format!(r"
SELECT 
    ld.day,
    ld.seconds,
    ld.song_id
    -- ld.cumulative_seconds
FROM listening_days ld
LEFT JOIN song_artists sa ON sa.song_id = ld.song_id
WHERE sa.artist_id = {artist}
  AND ld.day BETWEEN date('now', '{from} days', 'localtime') AND date('now', '{to} days', 'localtime')
ORDER BY ld.day ASC;
        ")).expect("prepare ko");
        let points = stmt.query_map([], |row| {

            let rec = DailyListenRecord {
                day: row.get(0).expect("Day in query"),
                seconds: row.get(1).expect("Seconds in query"),
                song_id: row.get(2).expect("Song in query")
                // cumulative_seconds: row.get(3).expect("Cumulative seconds in query")
            };

            Ok(rec)
        });

        let mut points_ok: Vec<DailyListenRecord> = vec![];
        if let Ok(points) = points {
            for point in points {
                if let Ok(p) = point {
                    points_ok.push(p);
                }
            }
        }

        let results = self.compute_buckets(points_ok.as_slice(), Local::now().naive_local().date(), bucket_size as i64, total_buckets as usize); // - Duration::days blablabla

        results
    }

    fn compute_buckets(
        &self,
        records: &[DailyListenRecord], 
        ref_date: NaiveDate,
        bucket_size_days: i64, 
        total_buckets: usize
    ) -> Vec<BucketPoint> {
        let mut results = Vec::new();

        for i in 0..total_buckets {
            // Calcola i confini del bucket (es. dal più recente a ritroso)
            let date_end = ref_date - Duration::days((i as i64) * bucket_size_days);
            let date_start = date_end - Duration::days(bucket_size_days - 1);

            // Filtra i record che cadono all'interno di questo bucket
            let bucket_records: Vec<&DailyListenRecord> = records
                .iter()
                .filter(|r| r.day >= date_start && r.day <= date_end)
                .collect();

            // Somma i secondi ascoltati in questo bucket
            let total_seconds: i64 = bucket_records.iter().map(|r| r.seconds as i64).sum();

            // Trova la canzone più ascoltata in questo bucket (tramite un semplice raggruppamento in-memory)
            /* let mut song_seconds: HashMap<&i64, i64> = HashMap::new();
            for r in &bucket_records {
                *song_seconds.entry(&r.song_id).or_insert(0) += r.seconds as i64;
            } */

            /* let top_song = song_seconds
                .into_iter()
                .max_by_key(|&(_, secs)| secs)
                .map(|(title, _)| title.to_string()); */

            results.push(BucketPoint {
                index: i as i32,
                date_start: date_start.to_string(),
                date_end: date_end.to_string(),
                cumulative_time: total_seconds as f64,
                point_time: total_seconds as f64,
            });
        }

        /* results.reverse();

        let stop = results.len()-1;
        results[0].cumulative_time = results[0].point_time;
        for i in 0..stop {
            results[i+1].cumulative_time = results[i].cumulative_time + results[i+1].point_time;
        }

        results.reverse(); */

        let stop = results.len()-1;
        results[stop].cumulative_time = results[stop].point_time;
        for i in (1..stop).rev() {
            results[i-1].cumulative_time = results[i].cumulative_time + results[i-1].point_time;
        }

        results
    }
}

#[derive(Debug)]
struct DailyListenRecord {
    song_id: i64,
    day: NaiveDate,
    seconds: f64
    // cumulative_seconds: f64
}

#[cfg(test)]
mod tests {
    use super::StatsStore;
    use crate::{Artist, Song};
    use rusqlite::Connection;

    fn test_store() -> StatsStore {
        let conn = Connection::open_in_memory().unwrap();
        StatsStore::recreate_database(&conn).unwrap();
        StatsStore::apply9changes(&conn).unwrap();
        StatsStore::apply10changes(&conn).unwrap();
        StatsStore::apply11changes(&conn).unwrap();
        StatsStore::apply12changes(&conn).unwrap();
        StatsStore { conn }
    }

    #[test]
    fn get_first_date_uses_today_when_listening_history_is_empty() {
        let store = test_store();
        let expected: String = store
            .conn
            .query_row("SELECT date('now')", [], |row| row.get(0))
            .unwrap();

        assert_eq!(store.get_first_date().unwrap(), expected);
    }

    #[test]
    fn get_first_date_returns_oldest_listening_day() {
        let store = test_store();
        store.conn.execute_batch(
            "
            INSERT INTO songs (id, hash, title, album, length)
            VALUES (1, 'test', 'Test song', 'Test album', 180);

            INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds) VALUES
                (1, '2025-02-01', 10, 10),
                (1, '2025-01-01', 20, 20);
            ",
        ).unwrap();

        assert_eq!(store.get_first_date().unwrap(), "2025-01-01");
    }

    #[test]
    fn delete_artist_removes_songs_and_all_song_data() {
        let mut store = test_store();
        store.conn.execute_batch(
            "
            INSERT INTO artists (id, name) VALUES
                (1, 'Target Artist'),
                (2, 'Collaborator'),
                (3, 'Unrelated Artist');

            INSERT INTO songs (id, hash, title, album, length) VALUES
                (10, 'shared', 'Shared Song', 'Album', 180),
                (11, 'exclusive', 'Exclusive Song', 'Album', 200),
                (12, 'unrelated', 'Unrelated Song', 'Album', 220);

            INSERT INTO song_artists (song_id, artist_id) VALUES
                (10, 1),
                (10, 2),
                (11, 1),
                (12, 3);

            INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds) VALUES
                (10, '2025-01-01', 30, 30),
                (11, '2025-01-01', 40, 40),
                (12, '2025-01-01', 50, 50);

            INSERT INTO lyrics (song_id, content, is_synced) VALUES
                (10, 'shared lyrics', 1),
                (11, 'exclusive lyrics', 1),
                (12, 'unrelated lyrics', 1);
            ",
        )
        .unwrap();

        assert!(store.delete_artist_by_id(1).unwrap());

        let remaining_artists: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM artists WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        let remaining_songs: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM songs WHERE id IN (10, 11)", [], |row| row.get(0))
            .unwrap();
        let remaining_song_data: i64 = store
            .conn
            .query_row(
                "
                SELECT
                    (SELECT COUNT(*) FROM song_artists WHERE song_id IN (10, 11)) +
                    (SELECT COUNT(*) FROM listening_days WHERE song_id IN (10, 11)) +
                    (SELECT COUNT(*) FROM lyrics WHERE song_id IN (10, 11))
                ",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let collaborator_remains: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM artists WHERE id = 2", [], |row| row.get(0))
            .unwrap();
        let unrelated_song_remains: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM songs WHERE id = 12", [], |row| row.get(0))
            .unwrap();

        assert_eq!(remaining_artists, 0);
        assert_eq!(remaining_songs, 0);
        assert_eq!(remaining_song_data, 0);
        assert_eq!(collaborator_remains, 1);
        assert_eq!(unrelated_song_remains, 1);
        assert!(!store.delete_artist_by_id(999).unwrap());
    }

    #[test]
    fn delete_song_removes_song_and_all_song_data() {
        let mut store = test_store();
        store.conn.execute_batch(
            "
            INSERT INTO artists (id, name) VALUES
                (1, 'Shared Artist'),
                (2, 'Unrelated Artist');

            INSERT INTO songs (id, hash, title, album, length) VALUES
                (10, 'target', 'Target Song', 'Album', 180),
                (11, 'unrelated', 'Unrelated Song', 'Album', 200);

            INSERT INTO song_artists (song_id, artist_id) VALUES
                (10, 1),
                (11, 1),
                (11, 2);

            INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds) VALUES
                (10, '2025-01-01', 30, 30),
                (11, '2025-01-01', 40, 40);

            INSERT INTO lyrics (song_id, content, is_synced) VALUES
                (10, 'target lyrics', 1),
                (11, 'unrelated lyrics', 1);
            ",
        )
        .unwrap();

        assert!(store.delete_song_by_id(10).unwrap());

        let remaining_song_data: i64 = store
            .conn
            .query_row(
                "
                SELECT
                    (SELECT COUNT(*) FROM songs WHERE id = 10) +
                    (SELECT COUNT(*) FROM song_artists WHERE song_id = 10) +
                    (SELECT COUNT(*) FROM listening_days WHERE song_id = 10) +
                    (SELECT COUNT(*) FROM lyrics WHERE song_id = 10)
                ",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let unrelated_song_remains: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM songs WHERE id = 11", [], |row| row.get(0))
            .unwrap();
        let artists_remain: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM artists", [], |row| row.get(0))
            .unwrap();

        assert_eq!(remaining_song_data, 0);
        assert_eq!(unrelated_song_remains, 1);
        assert_eq!(artists_remain, 2);
        assert!(!store.delete_song_by_id(999).unwrap());
    }

    #[test]
    fn insert_song_rejects_missing_and_blank_artists() {
        let mut store = test_store();

        let missing_artist = Song {
            id: None,
            hash: "missing".to_string(),
            title: "Missing".to_string(),
            album: "Album".to_string(),
            length: 180,
            artists: None,
            listened_time: 0.0,
            genre: None,
        };
        assert!(store.insert_song(&missing_artist).is_err());

        let blank_artist = Song {
            artists: Some(vec![Artist { id: None, name: "  ".to_string() }]),
            ..missing_artist
        };
        assert!(store.insert_song(&blank_artist).is_err());

        let count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM songs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn apply12changes_removes_artistless_songs_and_data() {
        let conn = Connection::open_in_memory().unwrap();
        StatsStore::recreate_database(&conn).unwrap();
        StatsStore::apply9changes(&conn).unwrap();
        StatsStore::apply10changes(&conn).unwrap();

        conn.execute_batch(
            "
            INSERT INTO songs (id, hash, title, album, length) VALUES
                (1, 'orphan', 'Orphan', 'Album', 180),
                (2, 'valid', 'Valid', 'Album', 180);

            INSERT INTO artists (id, name) VALUES (1, 'Valid Artist');
            INSERT INTO song_artists (song_id, artist_id) VALUES (2, 1);

            INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds) VALUES
                (1, '2025-01-01', 30, 30),
                (2, '2025-01-01', 40, 40);

            INSERT INTO lyrics (song_id, content, is_synced) VALUES
                (1, 'orphan lyrics', 1),
                (2, 'valid lyrics', 1);
            ",
        ).unwrap();

        StatsStore::apply12changes(&conn).unwrap();

        let orphan_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM songs WHERE id = 1", [], |row| row.get(0))
            .unwrap();
        let orphan_history_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM listening_days WHERE song_id = 1", [], |row| row.get(0))
            .unwrap();
        let orphan_lyrics_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM lyrics WHERE song_id = 1", [], |row| row.get(0))
            .unwrap();

        assert_eq!(orphan_count, 0);
        assert_eq!(orphan_history_count, 0);
        assert_eq!(orphan_lyrics_count, 0);
    }

    #[test]
    fn get_top_songs_handles_missing_artist_rows_without_null_type_error() {
        let mut store = test_store();
        store.conn.execute_batch(
            "
            INSERT INTO songs (id, hash, title, album, length) VALUES
                (1, 'orphan', 'Orphan', 'Album', 180);
            INSERT INTO listening_days (song_id, day, seconds, cumulative_seconds)
            VALUES (1, date('now'), 30, 30);
            ",
        ).unwrap();

        let songs = store.get_top_songs(-365, 10).unwrap();
        assert_eq!(songs.len(), 1);
        assert!(songs[0].artists.as_ref().is_some_and(Vec::is_empty));
    }
}
