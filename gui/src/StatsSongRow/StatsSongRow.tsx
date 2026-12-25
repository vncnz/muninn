import { invoke } from "@tauri-apps/api/core";
import { ContextMenu } from "../ContextMenu/ContextMenu";
import { songStatTable } from "../types";
import { artistsToString, timeConversion } from "../utils";
import classes from "./StatsSongRow.module.scss";

export function StatsSongRow({
    song,
    max,
    idd,
    position,
    onDeleted,
    onGenreChanged
}: {
    song: songStatTable;
    max: number;
    idd: number;
    position: number;
    onDeleted: () => void;
    onGenreChanged: () => void;
}) {
    return (
        <ContextMenu items={[{
            label: "Change genre",
            onSelect: async () => {
                const enteredGenre = window.prompt(
                    `Genre for ${song.title}:`,
                    song.genre ? String(song.genre) : ""
                );
                if (enteredGenre === null) return;

                const genre = enteredGenre.trim().toLowerCase();
                await invoke("set_song_genre", { songId: song.id, genre });
                onGenreChanged();
            }
        }, {
            label: "Delete song",
            destructive: true,
            onSelect: async () => {
                const confirmed = window.confirm(
                    `Permanently delete ${song.title}, including its listening history and lyrics?`
                );
                if (!confirmed) return;

                const deleted = await invoke<boolean>("delete_song", { songId: song.id });
                if (!deleted) {
                    throw new Error("The song no longer exists.");
                }
                onDeleted();
            }
        }]}>
            <div className={classes.songstatrow + ' id-' + idd}>
                <div className={classes.time}>
                    <span className={classes.position}>{position}.</span>
                    <div className={classes.progressBar}>
                        <div style={{ height: `${((song.listened_time as number) / max) * 100}%` }}></div>
                    </div>
                    <div className={classes.listened}>{timeConversion(song.listened_time)}<span className={classes.duration}>&nbsp;/&nbsp;{timeConversion(song.length)}</span></div>
                </div>
                <div className={classes.title}>{song.title}</div>
                <div className={classes.artist_album}>
                    <span className={classes.artist}>{artistsToString(song.artists)}</span>
                    <span className={classes.album}>&nbsp;/&nbsp;{song.album}</span>
                    { song.genre && (
                        <span className={classes.genre}>&nbsp;/&nbsp;{song.genre}</span>
                    ) }
                </div>
            </div>
        </ContextMenu>
    )
}
