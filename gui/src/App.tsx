import { useState, useEffect, useCallback } from "react";
import { listen } from "@tauri-apps/api/event";
import "./App.css";
import { AlbumStat, ArtistStat, SocketEventMsg, SongPlaying, songStatTable } from "./types";
import { Playing } from "./Playing/Playing";
import { Lyrics } from "./Lyrics/Lyrics";
import { StatsGeneric } from "./StatsGeneric/StatsGeneric";
import { StatsArtistRow } from "./StatsArtistRow/StatsArtistRow";
import { invoke } from "@tauri-apps/api/core";
import { StatsAlbumRow } from "./StatsAlbumRow/StatsAlbumRow";
import { StatsSongRow } from "./StatsSongRow/StatsSongRow";
import { SongsHistoryChart } from "./SongsHistoryChart/SongsHistoryChart";
import { ArtistsHistoryChart } from "./ArtistsHistoryChart/ArtistsHistoryChart";
import { ArtistsHistoryHeatmap } from "./ArtistsHistoryHeatmap/ArtistsHistoryHeatmap";
import React from "react";
import { LyricsProvider } from "./providers/LyricsProvider";

let SongsHistoryChartMemorized = React.memo(() => {
  return <SongsHistoryChart key='historyS' />
})
let ArtistsHistoryChartMemorized = React.memo(() => {
  return <ArtistsHistoryChart key='historyA' />
})
let ArtistsHistoryHeatmapMemorized = React.memo(() => {
  return <ArtistsHistoryHeatmap key='historyAheatmap' />
})

function App() {
  const [song, setSong] = useState({
    metadata: { key: '', title: '', artists: [], album: '', length: 0, listened_time: 0 },
    position: 0
  } as SongPlaying);

  const [groupType, setGroupType] = useState('song')
  const [lyrics, setLyrics] = useState<String|null>(null)
  const [artistStatsReloadKey, setArtistStatsReloadKey] = useState(0)
  const [songStatsReloadKey, setSongStatsReloadKey] = useState(0)
  const [statsPeriod, setStatsPeriod] = useState(-1000000)
  // const [showHistory, setShowHistory] = useState<null|'songs'|'artists'>('songs')

  const [selectedTab, setSelectedTab] = useState<'lyrics'|'ranks'|'graphs1'|'graphs2'|'graphs3'>('lyrics')

  
  useEffect(() => {
    let disposed = false
    let receivedPlayingEvent = false
    let unlisten: (() => void) | undefined

    const setup = async () => {
      const stopListening = await listen<SocketEventMsg>("mpris-event", (event) => {
        const { resource, data } = event.payload
        if (resource === 'playing') {
          try {
            if (typeof data !== 'string') {
              throw new Error('Playing event data was not a JSON string')
            }
            const playing = JSON.parse(data) as SongPlaying
            receivedPlayingEvent = true
            setSong(playing)
          } catch (error) {
            console.error('Unable to read playing event', error)
          }
        } else if (resource === 'lyrics') {
          if (typeof data === 'string') {
            setLyrics(data)
          } else {
            console.error('Lyrics event data was not a string', data)
          }
        }
      })
      if (disposed) {
        stopListening()
        return
      }
      unlisten = stopListening

      try {
        const currentSong = await invoke<SongPlaying | null>("get_current_playing")
        if (!disposed && !receivedPlayingEvent && currentSong) {
          setSong(currentSong)
        }
      } catch (error) {
        console.error('Unable to retrieve the currently playing song', error)
      }
    }

    void setup().catch((error) => {
      console.error('Unable to subscribe to playback events', error)
    })

    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  function nextSelectedTab () {
    if (selectedTab === 'lyrics') setSelectedTab('ranks')
    else if (selectedTab === 'ranks') setSelectedTab('graphs1')
    else if (selectedTab === 'graphs1') setSelectedTab('graphs2')
    else if (selectedTab === 'graphs2') setSelectedTab('graphs3')
    else setSelectedTab('lyrics')
  }
  
  function selectTab(type: string) {
    setGroupType(type)
  }

  const loadSongStats = useCallback(
    (from: number, _to: number, limit: number) =>
      invoke("get_stats_all", { from, limit }) as Promise<songStatTable[]>,
    []
  )

  const loadArtistStats = useCallback(
    (from: number, _to: number, limit: number) =>
      invoke("get_top_artists", { from, limit }) as Promise<ArtistStat[]>,
    []
  )

  const loadAlbumStats = useCallback(
    (from: number, _to: number, limit: number) =>
      invoke("get_top_albums", { from, limit }) as Promise<AlbumStat[]>,
    []
  )

  const loadGenreStats = useCallback(
    (from: number, _to: number, limit: number) =>
      invoke("get_top_genres", { from, limit }) as Promise<AlbumStat[]>,
    []
  )

  const SongRow = useCallback(({ item, max, idd, position }: {
    item: songStatTable;
    max: number;
    idd: number;
    position: number;
  }) => (
    <StatsSongRow
      song={item}
      max={max}
      idd={idd}
      position={position}
      onDeleted={() => setSongStatsReloadKey((key) => key + 1)}
      onGenreChanged={() => setSongStatsReloadKey((key) => key + 1)}
    />
  ), [])

  const ArtistRow = useCallback(({ item, max, idd, position }: {
    item: ArtistStat;
    max: number;
    idd: number;
    position: number;
  }) => (
    <StatsArtistRow
      artist={item}
      max={max}
      idd={idd}
      position={position}
      onDeleted={() => setArtistStatsReloadKey((key) => key + 1)}
    />
  ), [])

  const AlbumRow = useCallback(({ item, max, idd, position }: {
    item: AlbumStat;
    max: number;
    idd: number;
    position: number;
  }) => <StatsAlbumRow album={item} max={max} idd={idd} position={position} />, [])

  const filterSongs = (item: songStatTable, query: string) => {
    return !!(item.title.toLowerCase().indexOf(query) > -1 ||
           item.album.toLowerCase().indexOf(query) > -1 ||
           item.artists.some(a => a.name.toLowerCase().indexOf(query) > -1) ||
           (item.genre && item.genre.toLowerCase().indexOf(query) > -1))
  }
  const filterArtists = (item: ArtistStat, query: string) => {
    return item.name.toLowerCase().indexOf(query) > -1
  }

  let currentTab = null
  if (groupType == 'song') {
    // currentTab = <StatsSong playingId={song.metadata.id} />
    currentTab = <StatsGeneric<songStatTable>
      loadFn={loadSongStats}
      Row={SongRow}
      getValue={(a) => a.listened_time}
      period={statsPeriod}
      setPeriod={setStatsPeriod}
      refreshLabel="Refresh Song Stats"
      reloadKey={songStatsReloadKey}
      highlightId={song.metadata.id}
      key='song'
      filterFunction={filterSongs}
    />
  } else if (groupType == 'artist') {
    currentTab = <StatsGeneric<ArtistStat>
      loadFn={loadArtistStats}
      getValue={(a) => a.listened_time}
      period={statsPeriod}
      setPeriod={setStatsPeriod}
      refreshLabel="Refresh Artist Stats"
      reloadKey={artistStatsReloadKey}
      key='artist'
      filterFunction={filterArtists}
      Row={ArtistRow}
    />
  } else if (groupType == 'album') {
    currentTab = <StatsGeneric<AlbumStat>
      loadFn={loadAlbumStats}
      Row={AlbumRow}
      getValue={(a) => a.listened_time}
      period={statsPeriod}
      setPeriod={setStatsPeriod}
      refreshLabel="Refresh Album Stats"
      key='album'
    />
  } else if (groupType == 'genre') {
    currentTab = <StatsGeneric<AlbumStat>
      loadFn={loadGenreStats}
      Row={AlbumRow}
      getValue={(a) => a.listened_time}
      period={statsPeriod}
      setPeriod={setStatsPeriod}
      refreshLabel="Refresh Genre Stats"
      key='genre'
    />
  }

  let mainTab = null
  let buttonSymbol = null
  if (selectedTab === 'lyrics') {
    mainTab = <div className="lyrics-section">
                <Lyrics playing={song} raw={lyrics} />
              </div>
    buttonSymbol = '∑'
  } else if (selectedTab === 'ranks') {
    mainTab = <div className="stats-section">
                <div className="stats-type-selector">
                  <a onClick={() => { selectTab('song') }} className={groupType === 'song' ? 'active' : ''}>By song</a>
                  <a onClick={() => { selectTab('artist') }} className={groupType === 'artist' ? 'active' : ''}>By artist</a>
                  <a onClick={() => { selectTab('album') }} className={groupType === 'album' ? 'active' : ''}>By album</a>
                  <a onClick={() => { selectTab('genre') }} className={groupType === 'genre' ? 'active' : ''}>By genre</a>
                </div>
                {currentTab}
              </div>
    buttonSymbol = 'f(s)'
  } else if (selectedTab === 'graphs1') {
    mainTab = <SongsHistoryChartMemorized key='historyS' />
    buttonSymbol = 'f(a)'
  } else if (selectedTab === 'graphs2') {
    mainTab = <ArtistsHistoryChartMemorized key='historyA' />
    buttonSymbol = 'H(a)'
  } else if (selectedTab === 'graphs3') {
    mainTab = <ArtistsHistoryHeatmapMemorized key='historyAheatmap' />
    buttonSymbol = '✕'
  }

  return (
    <LyricsProvider>
    <main className="container">
      <button className="toggle-graph-button" onClick={() => {nextSelectedTab()}}>{buttonSymbol}</button>
      <div className="playing-info">
        <Playing playing={song} />
      </div>
      <div className="maintab">
        {mainTab}
      </div>

    </main>
    </LyricsProvider>
  );
}

export default App;
