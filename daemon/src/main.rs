use std::sync::{Arc, Mutex, mpsc};
use std::sync::mpsc::{Sender,Receiver};
use log::logger;
use shared::database::StatsStore;
use shared::SongPlaying;
use shared::SharedStore;

use std::env;
use std::path::{Path, PathBuf};

mod sock;
use crate::sock::send_string_to_socket;
use crate::sock::start_socket_dispatcher;
use crate::utils::LrcQuery;
use crate::utils::fetch_synced_lyrics;
use crate::utils::setup_logging;
use crate::utils::fetch_musicbrainz_genre;

mod utils;

mod mpris_manager;
use crate::mpris_manager::MprisManager;

fn expand_tilde(path: &Path) -> PathBuf {
    let s = path.to_str().unwrap_or("");
    if s.starts_with('~') {
        let home = env::var("HOME").expect("Variabile $HOME non impostata");
        PathBuf::from(s.replacen('~', &home, 1))
    } else {
        path.to_path_buf()
    }
}

fn main() {
    setup_logging(true, "/tmp/muninn_daemon.log").expect("Can't initialize logger!");
    log::info!("Starting");

    ctrlc::set_handler(move || {
        log::warn!("SIGTERM received!");
        logger().flush();
        std::process::exit(0);
    }).expect("Can't set ctrlc handler");

    let db_path = expand_tilde(Path::new("~/.local/share/com.vncnz.muninn/stats.sqlite"));
    let store: SharedStore = Arc::new(Mutex::new(StatsStore::new(&db_path).expect("Impossible to create database")));

    let genre_store = store.clone();
    std::thread::spawn(move || backfill_genres(genre_store));

    let store2 = store.clone();
    let (tx_playing, rx_playing): (Sender<SongPlaying>, Receiver<SongPlaying>) = mpsc::channel();

    let shared_state = Arc::new(Mutex::new(SharedState {
        last_lyrics: None,
        last_playing: None,
    }));
    let tx = start_socket_dispatcher("/tmp/muninn.sock", shared_state.clone()).ok();

    // Background listener
    std::thread::spawn(move || {
        MprisManager::new(store).start_listening(tx_playing);
    });

    daemon_loop(rx_playing, store2, tx, shared_state);
    log::info!("Exiting");
    logger().flush();
}

struct SharedState {
    last_lyrics: Option<String>,
    last_playing: Option<SongPlaying>,
}

fn backfill_genres(store: SharedStore) {
    let mut processed_ids = std::collections::HashSet::new();
    std::thread::sleep(std::time::Duration::from_secs(10));

    loop {
        let songs = {
            let guard = store.lock().unwrap();
            match guard.get_songs_without_genre(500) {
                Ok(songs) => songs,
                Err(err) => {
                    log::warn!("Unable to read songs for genre backfill: {err}");
                    return;
                }
            }
        };

        if songs.is_empty() {
            break;
        }

        let song_count = songs.len();
        let mut song_success = 0;
        let mut song_fail = 0;
        let mut song_skip = 0;
        let mut song_not_found = 0;

        for song in songs {
            let Some(song_id) = song.id else {
                song_skip += 1;
                // log::info!("Backfill progress: {}/{} (success: {}, fail: {}, skip: {}, not found: {})", processed_ids.len(), song_count, song_success, song_fail, song_skip, song_not_found);
                continue;
            };
            if processed_ids.contains(&song_id) {
                song_skip += 1;
                // log::info!("Backfill progress: {}/{} (success: {}, fail: {}, skip: {}, not found: {})", processed_ids.len(), song_count, song_success, song_fail, song_skip, song_not_found);
                continue;
            }

            let artists = song.artists
                .unwrap_or_default()
                .into_iter()
                .map(|artist| artist.name)
                .collect::<Vec<_>>();

            match fetch_musicbrainz_genre(&song.title, &artists, &song.album) {
                Ok(Some(genre)) => {
                    if let Err(err) = store.lock().unwrap().set_song_genre(song_id, &genre) {
                        log::warn!("Unable to store genre for song {song_id}: {err}");
                        song_fail += 1;
                    } else {
                        log::info!("Stored genre '{genre}' for song {} ({song_id})", song.title);
                        song_success += 1;
                        processed_ids.insert(song_id);
                    }
                }
                Ok(None) => {
                    log::debug!("No MusicBrainz genre found for {}", song.title);
                    song_not_found += 1;
                    processed_ids.insert(song_id);
                }
                Err(err) => {
                    log::warn!("MusicBrainz genre lookup failed for {}: {err:#}", song.title);
                    song_fail += 1;
                }
            }

            // log::info!("Backfill progress: {}/{} (success: {}, fail: {}, skip: {}, not found: {})", processed_ids.len(), song_count, song_success, song_fail, song_skip, song_not_found);

            std::thread::sleep(std::time::Duration::from_secs(3));
        }

        log::info!("Backfill progress: {} (success: {}, fail: {}, skip: {}, not found: {})", song_count, song_success, song_fail, song_skip, song_not_found);

        std::thread::sleep(std::time::Duration::from_secs(1_800));
    }
}

fn fetch_genre_for_played_song(store: SharedStore, song: shared::Song) {
    let Some(song_id) = song.id else { return };

    let already_filled = {
        let guard = store.lock().unwrap();
        guard.get_song_by_id(song_id)
            .ok()
            .flatten()
            .and_then(|song| song.genre)
            .is_some()
    };
    if already_filled { return; }

    let artists = song.artists.unwrap_or_default()
        .into_iter()
        .map(|artist| artist.name)
        .collect::<Vec<_>>();

    match fetch_musicbrainz_genre(&song.title, &artists, &song.album) {
        Ok(Some(genre)) => {
            if let Err(err) = store.lock().unwrap().set_song_genre(song_id, &genre) {
                log::warn!("Unable to store genre for song {song_id}: {err}");
            } else {
                log::info!("Stored genre '{genre}' for song {song_id}");
            }
        }
        Ok(None) => log::debug!("No MusicBrainz genre found for {}", song.title),
        Err(err) => log::warn!("MusicBrainz genre lookup failed for {}: {err:#}", song.title),
    }
}

fn daemon_loop (rx_playing: Receiver<SongPlaying>, store2: Arc<Mutex<StatsStore>>, tx: Option<Sender<String>>, shared_state: Arc<Mutex<SharedState>>) {
    let mut last_song_id: Option<i32> = None;
    
    // let mut lyrics_engine = Lyrics::new();
    while let Ok(song) = rx_playing.recv() {
        shared_state.lock().unwrap().last_playing = Some(song.clone());

        if let Some(song_id) = song.metadata.id {
            let song_clone = song.clone();

            // Lyrics stuff
            let changed = song.metadata.id != last_song_id;
            last_song_id = song.metadata.id;
            if changed {
                let genre_store = store2.clone();
                let genre_song = song.metadata.clone();
                std::thread::spawn(move || fetch_genre_for_played_song(genre_store, genre_song));

                if !send_string_to_socket("lyrics".to_string(), "".to_string(), tx.clone().unwrap().clone()) {
                    // Nothing
                }
                let read = store2.lock().unwrap().get_lyrics_by_song_id(song_id);
                if let Ok((lyrics, _synced)) = read {
                    log::info!("Lyrics found in the database");
                    shared_state.lock().unwrap().last_lyrics = Some(lyrics.clone());
                    if !send_string_to_socket("lyrics".to_string(), lyrics, tx.clone().unwrap().clone()) {
                        break;
                    }
                } else {
                    log::info!("No lyrics in the database");

                    if let Some(arts) = song.metadata.artists {
                        let raw_artist = arts.iter().map(|s| s.name.clone()).collect::<Vec<String>>().join(",");

                        let resp = fetch_synced_lyrics(LrcQuery {
                            artist: &raw_artist,
                            title: &song.metadata.title,
                            album: &song.metadata.album,
                            duration: song.metadata.length as u32
                        });

                        match resp {
                            Ok(lyrics) => {
                                log::info!("About to insert");
                                if let Err(err) = store2.lock().unwrap().insert_lyrics(song_id, lyrics.clone(), true) {
                                    log::info!("Error inserting lyrics in the database {err}");
                                } else {
                                    log::info!("Lyrics inserted in the database");
                                }
                                shared_state.lock().unwrap().last_lyrics = Some(lyrics.clone());
                                if !send_string_to_socket("lyrics".to_string(), lyrics, tx.clone().unwrap().clone()) {
                                    break;
                                }
                            },
                            Err(err) => {
                                log::error!("{:?}", err);
                                shared_state.lock().unwrap().last_lyrics = None;
                            }
                        }
                    } else {
                        log::warn!("No artists");
                        shared_state.lock().unwrap().last_lyrics = None;
                    }
                }
            }

            // GUI notification
            let json_val_result = serde_json::to_value(song_clone);
            if let Ok(json_val) = json_val_result {
                if !send_string_to_socket("playing".to_string(), json_val.to_string(), tx.clone().unwrap().clone()) {
                    log::info!("Dispatcher terminated, exiting...");
                    break;
                }
            } else {
                log::warn!("Error converting song:PlayingData to json");
            }
        }
    }
}