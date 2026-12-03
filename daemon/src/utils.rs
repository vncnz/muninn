use std::fs::OpenOptions;
use anyhow::{Context, Result};
use serde::Deserialize;
use reqwest::blocking::Client;

pub fn setup_logging(quiet: bool, log_path: &str) -> anyhow::Result<()> {
    let mut config = fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "{}[{}] {}",
                chrono::Local::now().format("[%Y-%m-%d][%H:%M:%S]"),
                // record.target(),
                record.level(),
                message
            ))
        })
        .level(log::LevelFilter::Info);

    // 1. Destinazione FILE (Sempre attiva)
    let log_file = OpenOptions::new()
        .write(true)
        .create(true)
        // .append(true) // if persistent
        .truncate(true) // new at each start
        .open(log_path)
        .context("Impossible to open log file in /tmp")?;
    let buffered_writer = std::io::BufWriter::new(log_file);
    
    config = config.chain(Box::new(buffered_writer) as Box<dyn std::io::Write + Send>);

    if !quiet {
        config = config.chain(std::io::stdout());
    }

    config.apply().context("Logger can't be initialized")?;
    Ok(())
}

/*
pub fn to_human (secs: i64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

use reqwest::blocking::Client as bClient;

pub fn get_song_blocking(title: &str, art: &str, alb: &str, dur: f64) -> Result<String, reqwest::Error> {
    let url = format!(
        "https://lrclib.net/api/get?artist_name={art}&track_name={title}&album_name={alb}&duration={dur}"
    );

    log::info!("Fetching song lyrics".into());
    let client = bClient::new();
    let resp = client.get(&url).send()?.text();
    log::info!("Fetched song lyrics".into());
    resp
    // reqwest::blocking::get(url).text()?
}
*/


#[allow(unused)]
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LrcResponse {
    pub id: u32,
    pub name: String,
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
    pub album_name: Option<String>,
    pub duration: Option<f64>,
    pub synced_lyrics: Option<String>,
    pub plain_lyrics: Option<String>,
}

#[derive(Debug)]
pub struct LrcQuery<'a> {
    pub artist: &'a str,
    pub title: &'a str,
    pub album: &'a str,
    pub duration: u32,
}

#[derive(Deserialize, Debug)]
struct MusicBrainzSearchResponse {
    recordings: Vec<MusicBrainzRecording>,
}

#[derive(Deserialize, Debug)]
struct MusicBrainzRecording {
    #[serde(default)]
    genres: Vec<MusicBrainzCountedName>,
    #[serde(default)]
    tags: Vec<MusicBrainzCountedName>,
}

#[derive(Deserialize, Debug)]
struct MusicBrainzCountedName {
    name: String,
    #[serde(default)]
    count: i32,
}

fn clean_musicbrainz_title(title: &str) -> String {
    let mut cleaned = String::new();
    let mut annotation_depth = 0;

    for character in title.chars() {
        match character {
            '(' | '[' => annotation_depth += 1,
            ')' | ']' if annotation_depth > 0 => annotation_depth -= 1,
            ')' | ']' => {}
            _ if annotation_depth == 0 => cleaned.push(character),
            _ => {}
        }
    }

    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        title.trim().to_string()
    } else {
        cleaned
    }
}

pub fn fetch_musicbrainz_genre(title: &str, artists: &[String], album: &str) -> Result<Option<String>> {
    let artist = artists.join(" ");
    let title = clean_musicbrainz_title(title);
    let mut query = format!("recording:\"{title}\" AND artist:\"{artist}\"");
    let album = album.trim();
    if !album.is_empty() {
        query.push_str(&format!(" AND release:\"{album}\""));
    }
    let client = Client::builder()
        .user_agent("Muninn/1.0 (https://github.com/vncnz/muninn)")
        .build()?;

    let response = client
        .get("https://musicbrainz.org/ws/2/recording/")
        .query(&[("query", query), ("fmt", "json".to_string()), ("limit", "10".to_string())])
        .send()
        .context("MusicBrainz request error")?
        .error_for_status()
        .context("MusicBrainz returned an HTTP error")?;

    let data: MusicBrainzSearchResponse = response
        .json()
        .context("Error parsing MusicBrainz JSON")?;

    let mut genres: Vec<(i32, String)> = Vec::new();
    for recording in &data.recordings {
        for genre in recording.genres.iter().chain(&recording.tags) {
            let name = genre.name.trim();
            if !name.is_empty() {
                genres.push((genre.count, name.to_lowercase()));
            }
        }
    }

    genres.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(genres
        .first()
        .map(|(_, name)| name.trim().to_string())
        .filter(|name| !name.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::clean_musicbrainz_title;

    #[test]
    fn removes_parenthetical_and_bracketed_title_annotations() {
        assert_eq!(
            clean_musicbrainz_title("Song Title (feat. Someone) [Remastered]"),
            "Song Title"
        );
    }

    #[test]
    fn removes_nested_annotations_and_normalizes_whitespace() {
        assert_eq!(
            clean_musicbrainz_title("Song (Live (2024)) Version"),
            "Song Version"
        );
    }

    #[test]
    fn falls_back_to_original_when_title_is_only_an_annotation() {
        assert_eq!(clean_musicbrainz_title("(feat. Someone)"), "(feat. Someone)");
    }
}

pub fn fetch_synced_lyrics(query: LrcQuery) -> Result<String> {
    let client = Client::builder()
        .user_agent("Muninn/1.0 (vncnz on GitHub)") 
        .build()?;

    // Costruiamo l'URL in modo sicuro gestendo l'encoding dei caratteri speciali
    let url = "https://lrclib.net/api/get";
    
    let response = client
        .get(url)
        .query(&[
            ("artist_name", query.artist),
            ("track_name", query.title),
            ("album_name", query.album),
            ("duration", &query.duration.to_string()),
        ])
        .send()
        .context("LRCLIB Request error")?;

    // Gestione degli stati HTTP non 200 (es. 404 se non trova nulla)
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(anyhow::anyhow!("Lyrics not found for {:?}", query));
    }

    let data: LrcResponse = response
        .error_for_status()? // Converte errori 4xx/5xx in Result::Err
        .json()
        .context("Error in JSON parsing")?;

    // Estraiamo i testi sincronizzati, gestendo il caso in cui siano null/assenti
    data.synced_lyrics
        .ok_or_else(|| anyhow::anyhow!("Track ok but with no synced lyrics"))
}