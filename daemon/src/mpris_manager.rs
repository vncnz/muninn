use std::process::Command;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use crate::{SharedStore, SongPlaying};
use shared::database::StatsStore;
use shared::Song;

// const MAX_VALID_LENGTH_SECS: f64 = 86400.0;
// const MIN_TIME_TO_SAVE_SECS: f64 = 10.0;



/* impl SongInfo {
    fn new (evt: String) -> Option<SongInfo> {
        // let parts = evt.split("\x1F").collect::<Vec<&str>>();
        let values: Vec<String> = evt
            .split('\x1F')
            .map(|s| s.to_string())
            .collect();

        if values.len() == 4 {
            let [title, artist, album, length] =
                values.try_into().expect("exactly 4 fields expected");
            let length = if let Ok(l) = length.parse::<i64>() { l } else { i64::MAX };
            let len_secs = (length as f64) / 1000.0 / 1000.0;

            return Some(SongInfo {
                key: format!("{}\x1F{}\x1F{}", title, artist, album),
                title,
                artist,
                album,
                len_secs
            })
        }
        None
    }
} */
/* impl PartialEq for SongInfo {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
} */



pub struct MprisManager {
    shared_store: std::sync::Arc<std::sync::Mutex<StatsStore>>
}

/* impl Drop for MprisManager {
    fn drop(&mut self) {
        log::info!("DROP!");
    }
} */

impl MprisManager {
    pub fn new (shared_store: SharedStore) -> MprisManager {
        MprisManager {
            // stats: HashMap::new()
            shared_store
        }
    }

    pub fn start_listening (&mut self, tx_playing: Sender<SongPlaying>) {
        // let _ = app.emit("mpris-event", msg);

        // let mut last_active_player: String = String::new();

        let mut current: Option<Song> = None;
        // current.metadata.len_secs = MAX_VALID_LENGTH_SECS + 1.0;
        let mut last_position = -1.0;
        let mut cumulative_time = 0.0;

        loop {
            thread::sleep(Duration::from_millis(900));

            // Getting the list of open players
            let players_out = Command::new("playerctl")
                .arg("--list-all")
                .output();

            let players_raw = match players_out {
                Ok(out) => String::from_utf8_lossy(&out.stdout).to_string(),
                Err(_) => continue,
            };

            let players: Vec<String> = players_raw
                .lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();

            if players.is_empty() {
                continue;
            }

            // Looking for an active player
            let mut active: Option<String> = None;

            for p in &players {
                let status_out = Command::new("playerctl")
                    .arg("-p").arg(p)
                    .arg("status")
                    .output();

                if let Ok(out) = status_out {
                    let st = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if st == "Playing" {
                        active = Some(p.clone());
                        break;
                    }
                }
            }

            let Some(active_player) = active else {
                flush_current_track(&self.shared_store, &current, &mut cumulative_time);
                continue;
            };

            // Forcing refresh if active player is not the same
            /*let force_update = active_player != last_active_player;
            if force_update {
                last_active_player = active_player.clone();
            }*/

            // Getting the metadata string
            let full_track_key = pc_allmeta(&active_player); // format!("{}\x1F{}\x1F{}\x1F{}", title, artist, album, duration_raw);

            let metadata: Vec<&str> = full_track_key.split('\x1F').collect();
            let [title, artist, album, length, url]: [&str; 5] = match metadata.try_into() {
                Ok(fields) => fields,
                Err(_) => {
                    log::debug!("Skipping player with incomplete MPRIS metadata");
                    flush_current_track(&self.shared_store, &current, &mut cumulative_time);
                    current = None;
                    last_position = -1.0;
                    continue;
                }
            };

            if let Some(reason) = track_filter_reason(title, artist, length, url) {
                log::debug!("Skipping MPRIS item ({reason}): {title} / {artist} / {length} / {url}");
                flush_current_track(&self.shared_store, &current, &mut cumulative_time);
                current = None;
                last_position = -1.0;
                continue;
            }

            let position = parse_position(pc_position(&active_player));

            let track_key = format!("{title}\x1F{artist}\x1F{album}\x1F{length}");
            let track_hash = format!("{title}\x1F{artist}\x1F{album}");
            // log::info!("Track hash: {}, length: {}", track_hash, length);

            if current.as_ref().map_or(true, |song| song.hash != track_hash) {
                flush_current_track(&self.shared_store, &current, &mut cumulative_time);
                let on_database: Option<Song> = check_database(self.shared_store.clone(), track_hash);

                if on_database.is_some() {
                    current = on_database;
                } else {
                    let current_candidate = Song::new(track_key.clone());
                    if current_candidate.is_some() {
                        let save = current_candidate.as_ref().unwrap().artists.iter().len() > 0;
                        if save {
                            eprint!("{:?}", current_candidate.as_ref().unwrap().artists.iter());
                            let mut store = self.shared_store.lock().expect("StatsStore poisoned");
                            log::info!("Inserting new track {:?} ({}) into database", current_candidate.as_ref().unwrap().hash, current_candidate.as_ref().unwrap().hash.len());
                            current = Some(store.insert_song(current_candidate.as_ref().unwrap()).expect("Impossible to insert song"));
                        } else {
                            log::info!("Skipping track key without artist(s): {}", track_key);
                            current = current_candidate;
                        }
                    } else {
                        log::warn!("Impossible to parse track key: {}", track_key);
                    }
                }
                cumulative_time = 0.0;
            }

            if last_position < position {
                cumulative_time += 1.0;
            }
            last_position = position;
            if current.is_some() {
                if current.clone().unwrap().length > 86_400 {
                    let length = if let Ok(l) = length.parse::<i64>() { l } else { i64::MAX };
                    let len_secs = ((length as f64) / 1000.0 / 1000.0) as i32;
                    if len_secs <= 86_400 {
                        let mut c = current.clone().unwrap();
                        let mut store = self.shared_store.lock().expect("StatsStore poisoned");
                        if store.fix_song_length(c.id.unwrap(), len_secs).is_ok() {
                            log::info!("Fixed length {len_secs} for song {:?}", c.id);
                            c.length = len_secs;
                            current = Some(c);
                        }
                    }
                }
                let _ = tx_playing.send(SongPlaying { metadata: current.clone().unwrap(), position });
            }

            // let maybe_server_response = get_song_blocking(&title, &artist, &album, duration_secs);
        }
    }
}

fn flush_current_track(
    shared_store: &SharedStore,
    current: &Option<Song>,
    cumulative_time: &mut f64,
) {
    if *cumulative_time > 0.0 {
        if let Some(song) = current.as_ref() {
            if let Some(song_id) = song.id {
                let mut store = shared_store.lock().expect("StatsStore poisoned");
                log::info!(
                    "Flushing track {} ({song_id}) with time {}",
                    song.hash,
                    *cumulative_time
                );
                store
                    .increase_time(song_id, *cumulative_time)
                    .expect("Impossible to update time");
            }
        }
    }
    *cumulative_time = 0.0;
}

fn track_filter_reason(
    title: &str,
    artist: &str,
    duration: &str,
    url: &str,
) -> Option<&'static str> {
    if title.trim().is_empty() || artist.trim().is_empty() {
        return Some("missing title or artist");
    }

    if title.to_ascii_lowercase().contains("advertisement") {
        return Some("advertisement title");
    }

    let Ok(duration_micros) = duration.parse::<u64>() else {
        return Some("invalid duration");
    };
    if duration_micros == 0 || duration_micros > 86_400_000_000 {
        return Some("invalid duration");
    }

    if is_excluded_url(url) {
        return Some("excluded media URL");
    }

    None
}

fn is_excluded_url(url: &str) -> bool {
    let url = url.trim().to_ascii_lowercase();
    let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let (authority, path) = rest
        .split_once('/')
        .map_or((rest, ""), |(authority, path)| (authority, path));
    let host = authority
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim_end_matches('.');

    let excluded_hosts = [
        "web.telegram.org",
        "reddit.com",
        "redd.it",
        "redditmedia.com",
        "youtube.com"
    ];
    if excluded_hosts
        .iter()
        .any(|blocked| host == *blocked || host.ends_with(&format!(".{blocked}")))
    {
        return true;
    }

    let path = path.split(['?', '#']).next().unwrap_or("");
    if path.split('/').any(|segment| segment == "tmp") {
        return true;
    }

    let filename = path.rsplit('/').next().unwrap_or("");
    let extension = filename.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    matches!(
        extension,
        "mkv" | "mov" | "mp4" | "webm" | "avi" | "m4v" | "mpeg" | "mpg" | "flv" | "wmv" | "3gp"
            | "tmp"
    )
}

fn check_database(shared_store: Arc<Mutex<StatsStore>>, track_hash: String) -> Option<Song> {
    let store = shared_store.lock().expect("StatsStore poisoned");
    // log::info!("Looking for track hash {:?} ({}) in database", track_hash, track_hash.len());
    if let Ok(opt_song) = store.get_song_by_hash(&track_hash) {
        if let Some(song) = opt_song {
            log::info!("Found track {} in database", song.id.unwrap());
            Some(song)
        } else {
            log::info!("Track {} not found in database", track_hash);
            None
        }
    } else {
        log::error!("Track {} not found in database -- QUERY ERROR", track_hash);
        None
    }
}

fn parse_position(pos: String) -> f64 {
    let p: f64 = pos.parse().unwrap();
    let new_pos_secs = p / 1000.0 / 1000.0;
    new_pos_secs
}

pub fn pc_position(player: &str) -> String {
    let output = Command::new("playerctl")
        .arg("-p").arg(player)
        .arg("metadata")
        .arg("--format")
        .arg("'{{position}}'")
        .output();
        // .expect("failed to run playerctl for position");
    let position_dirt = String::from_utf8(output.unwrap().stdout).unwrap();
    if position_dirt != "" { 
        let mut chars = position_dirt.chars();
        chars.next();
        chars.next_back();
        chars.next_back();

        let position: String = chars.collect();
        // let p: f64 = position.parse().unwrap();
        // let new_pos_secs = p / 1000.0 / 1000.0;
        return position;
    }
    // else { false }
    "0".to_string()
}

// Helper for all metadata
fn pc_allmeta(player: &str) -> String {
    let out = Command::new("playerctl")
        .arg("-p").arg(player)
        .arg("metadata")
        .arg("--format")
        .arg("{{title}}\x1F{{artist}}\x1F{{album}}\x1F{{mpris:length}}\x1F{{xesam:url}}")
        .output();

    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{is_excluded_url, track_filter_reason};

    #[test]
    fn accepts_complete_song_metadata_without_a_url() {
        assert_eq!(
            track_filter_reason("Song", "Artist", "180000000", ""),
            None
        );
    }

    #[test]
    fn rejects_incomplete_and_invalid_track_metadata() {
        assert_eq!(
            track_filter_reason("Voice message", "", "10000000", ""),
            Some("missing title or artist")
        );
        assert_eq!(
            track_filter_reason("Song", "Artist", "0", ""),
            Some("invalid duration")
        );
        assert_eq!(
            track_filter_reason("Song", "Artist", "not-a-duration", ""),
            Some("invalid duration")
        );
        assert_eq!(
            track_filter_reason("Song", "Artist", "86400000001", ""),
            Some("invalid duration")
        );
    }

    #[test]
    fn rejects_advertisements_case_insensitively() {
        assert_eq!(
            track_filter_reason("ADVERTISEMENT: Try this", "Artist", "10000000", ""),
            Some("advertisement title")
        );
    }

    #[test]
    fn excludes_video_paths_and_chat_or_reddit_hosts_without_substring_false_positives() {
        assert!(is_excluded_url("https://media.example/song.mp4?source=player"));
        assert!(is_excluded_url("https://web.telegram.org/a"));
        assert!(is_excluded_url("https://old.reddit.com/r/music"));
        assert!(!is_excluded_url("https://example.com/song.mp3?next=.mp4"));
        assert!(!is_excluded_url("https://notreddit.com/song.mp3"));
        assert!(is_excluded_url("file:///tmp/audio"));
    }
}

// Helper for single metadata item
/* fn pc_meta(player: &str, field: &str) -> String {
    let out = Command::new("playerctl")
        .arg("-p").arg(player)
        .arg("metadata")
        .arg(field)
        .output();

    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "".into(),
    }
} */

/* fn pc_template(player: &str, field: &str) -> String {
    let out = Command::new("playerctl")
        .arg("-p").arg(player)
        .arg("metadata")
        .arg("--format")
        .arg(field)
        .output();

    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "".into(),
    }
} */
