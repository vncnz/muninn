use std::eprintln;
use std::sync::{Arc, Mutex};
use shared::database::StatsStore;
use shared::{AlbumStats, ArtistHistoryBuckets, ArtistHistoryStats, ArtistStats, SharedStats, SharedStore, Song, SongHistoryStats, SongPlaying, SongStats};
use std::collections::HashMap;
use tauri::{Emitter, Manager};

mod sock_listener;
use crate::sock_listener::ListenerSocket;
use std::time::Duration;

/* impl Drop for StatsStore {
    fn drop(&mut self) {
        eprintln!("DROP2");
    }
} */

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn get_first_date(store: tauri::State<'_, SharedStore>) -> Result<String, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_first_date().expect("Failed to get first date"))
}

#[tauri::command]
fn get_stats(state: tauri::State<'_, SharedStats>) -> Result<HashMap<String, SongStats>, String> {
    let stats = state.read().map_err(|_| "Stats poisoned")?;
    Ok(stats.iter().map(|(k,v)| (k.clone(), v.clone())).collect())

    // let store = store.lock().expect("StatsStore poisoned");
    // store.flush_track(&current_track)?;
}

#[tauri::command]
fn get_current_playing(state: tauri::State<'_, Arc<Mutex<Option<SongPlaying>>>>) -> Result<Option<SongPlaying>, String> {
    state
        .lock()
        .map(|song| song.clone())
        .map_err(|_| "Current song state poisoned".to_string())
}

#[tauri::command]
fn get_stats_all(store: tauri::State<'_, SharedStore>, from: i32, limit: i32) -> Result<Vec<Song>, String> {
    let store = store.lock().map_err(|_| "StatsStore poisoned".to_string())?;
    store
        .get_top_songs(from, limit)
        .map_err(|err| format!("Impossible to get songs: {err}"))
}

#[tauri::command]
fn get_top_artists(store: tauri::State<'_, SharedStore>, from: i32, limit: i32) -> Result<Vec<ArtistStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_top_artists(from, limit))
}

#[tauri::command]
fn delete_artist(store: tauri::State<'_, SharedStore>, artist_id: i32) -> Result<bool, String> {
    let mut store = store
        .lock()
        .map_err(|err| format!("StatsStore poisoned: {err}"))?;
    store
        .delete_artist_by_id(artist_id)
        .map_err(|err| format!("Failed to delete artist {artist_id}: {err}"))
}

#[tauri::command]
fn delete_song(store: tauri::State<'_, SharedStore>, song_id: i32) -> Result<bool, String> {
    let mut store = store
        .lock()
        .map_err(|err| format!("StatsStore poisoned: {err}"))?;
    store
        .delete_song_by_id(song_id)
        .map_err(|err| format!("Failed to delete song {song_id}: {err}"))
}

#[tauri::command]
fn get_top_albums(store: tauri::State<'_, SharedStore>, from: i32, limit: i32) -> Result<Vec<AlbumStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_top_albums(from, limit))
}

#[tauri::command]
fn get_top_genres(store: tauri::State<'_, SharedStore>, from: i32, limit: i32) -> Result<Vec<AlbumStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_top_genres(from, limit))
}

#[tauri::command]
fn get_songs_history(store: tauri::State<'_, SharedStore>, from: i32, to: i32, limit: i32, step: i32) -> Result<Vec<SongHistoryStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_songs_history(from, to, limit, step))
}
#[tauri::command]
fn get_artists_history(store: tauri::State<'_, SharedStore>, from: i32, to: i32, limit: i32, step: i32) -> Result<Vec<ArtistHistoryStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_artists_history(from, to, limit, step))
}
#[tauri::command]
fn get_songs_history_cumulative(store: tauri::State<'_, SharedStore>, from: i32, to: i32, limit: i32, step: i32) -> Result<Vec<SongHistoryStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_songs_history_cumulative(from, to, limit, step))
}

#[tauri::command]
fn get_artists_history_cumulative(store: tauri::State<'_, SharedStore>, from: i32, to: i32, limit: i32, step: i32) -> Result<Vec<ArtistHistoryStats>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    Ok(store.get_artists_history_cumulative(from, to, limit, step))
}

#[tauri::command]
fn get_artists_heatmap(store: tauri::State<'_, SharedStore>, to: i32, total_buckets: i32, limit: i32, step: i32) -> Result<Vec<ArtistHistoryBuckets>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    // let from = if cumulative { 10000 } else { to + total_buckets * step };
    let from = to + (total_buckets - 1) * step;
    let artists: Vec<ArtistStats> = store.get_top_artists(-from, limit);
    let mut result: Vec<ArtistHistoryBuckets> = vec![];
    for artist in artists {
        // store.get_artist_buckets(artist.id.unwrap_or_default(), 0, total_buckets + 1, step);
        let mut points = store.get_artist_buckets1(artist.id.unwrap_or_default(), 0, total_buckets + 1, step);
        points.remove(points.len() - 1);
        result.push(ArtistHistoryBuckets {
            id: artist.id.unwrap_or_default(),
            name: artist.name,
            points
        });
    }
    Ok(result)
}

#[tauri::command]
fn get_songs_by_id(store: tauri::State<'_, SharedStore>, idx: Vec<i32>) -> Result<Vec<Song>, String> {
    let store = store.lock().expect("StatsStore poisoned");
    let mut results = Vec::<Song>::new();
    for id in idx {
        if let Ok(Some(song)) = store.get_song_by_id(id) {
            results.push(song)
        }
    }
    Ok(results)
}

#[tauri::command]
fn set_position(secs: f64) -> Result<(), String> {
    let command = format!("playerctl position {}", secs);
    let output = std::process::Command::new("sh")
        .arg("-c")
        .arg(&command)
        .output()
        .map_err(|err| format!("Failed to run playerctl: {err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("playerctl failed: {stderr}"));
    }

    Ok(())
}

#[tauri::command]
fn set_song_genre(store: tauri::State<'_, SharedStore>, song_id: i32, genre: String) -> Result<(), String> {
    let mut store = store
        .lock()
        .map_err(|err| format!("StatsStore poisoned: {err}"))?;
    store
        .set_song_genre(song_id, &genre)
        .map_err(|err| format!("Failed to update genre for song {song_id}: {err}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // let manager = Arc::new(Mutex::new(MprisManager::new()));
            let app_handle = app.handle().clone();

            let data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to get app data dir");

            std::fs::create_dir_all(&data_dir)
                .expect("Failed to create app data dir");

            let db_path = data_dir.join("stats.sqlite");
            println!("Database path: {:?}", db_path);

            let store: SharedStore = Arc::new(Mutex::new(StatsStore::new(&db_path).expect("Impossible to create database")));

            // Register as global state
            app.manage(store.clone());

            let current_playing = Arc::new(Mutex::new(None::<SongPlaying>));
            app.manage(current_playing.clone());

            let mut sock = ListenerSocket::new("/tmp/muninn.sock");
            let current_playing_for_listener = current_playing.clone();

            std::thread::spawn(move || {
                loop {
                    sock.poll_messages();
                    if let Ok(data) = sock.rx.try_recv() {
                        if data.resource == "playing" {
                            if let Some(payload) = data.data.as_ref() {
                                let song = match payload {
                                    serde_json::Value::String(json) => serde_json::from_str(json),
                                    value => serde_json::from_value(value.clone()),
                                };
                                match song {
                                    Ok(song) => {
                                        *current_playing_for_listener.lock().unwrap() = Some(song);
                                    }
                                    Err(err) => eprintln!("Invalid playing event: {err}"),
                                }
                            }
                        }
                        // eprintln!("New event {:?}", data);
                        let _ = app_handle.emit("mpris-event", data);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            });

            // let stats_clone = stats.clone();

            // let (tx_playing, rx_playing): (Sender<SongPlaying>, Receiver<SongPlaying>) = mpsc::channel();

            // let _ = app.emit("mpris-event", SongPlaying { metadata: current.clone().unwrap(), position });

            // Background listener
            /*std::thread::spawn(move || {
                MprisManager::new(store).start_listening(tx_playing);
            });*/

            /*std::thread::spawn(move || {
                while let Ok(song) = rx_playing.recv() {
                    let _ = app_handle.emit("mpris-event", song);
                }
                println!("Closed MPRIS channel");
            });*/

            Ok(())
        })
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![get_stats, get_first_date, get_current_playing, get_stats_all, get_top_artists, delete_artist, delete_song, get_top_albums, get_top_genres, get_songs_history, get_artists_history, get_songs_history_cumulative, get_songs_by_id, get_artists_history_cumulative, set_position, get_artists_heatmap, set_song_genre])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
