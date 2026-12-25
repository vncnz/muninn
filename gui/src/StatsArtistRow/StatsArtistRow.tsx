import { ArtistStat } from "../types";
import { timeConversion } from "../utils";
import classes from "./StatsArtistRow.module.scss";
import { invoke } from "@tauri-apps/api/core";
import { ContextMenu } from "../ContextMenu/ContextMenu";


export function StatsArtistRow({
    artist,
    max,
    idd,
    position,
    onDeleted
}: {
    artist: ArtistStat;
    max: number;
    idd: number;
    position: number;
    onDeleted: () => void;
}) {

    return (
        <ContextMenu items={[{
            label: "Delete artist and songs",
            destructive: true,
            onSelect: async () => {
                if (artist.id === undefined) {
                    throw new Error("Cannot delete artist: missing artist ID.");
                }
                const confirmed = window.confirm(
                    `Permanently delete ${artist.name} and all its songs, including shared songs, listening history, and lyrics?`
                );
                if (!confirmed) return;

                const deleted = await invoke<boolean>("delete_artist", { artistId: artist.id });
                onDeleted();
                if (!deleted) {
                    throw new Error("The artist no longer exists.");
                }
            }
        }]}>
            <div className={classes.artiststatrow + ' id-' + idd}>
                <div className={classes.time}>
                    <span className={classes.position}>{position}.</span>
                    <div className={classes.progressBar}>
                        <div style={{ height: `${((artist.listened_time as number)/ max)*100}%` }}></div>
                    </div>
                    <div className={classes.listened}>{timeConversion(artist.listened_time)}</div>
                </div>
                <div className={classes.title}>{artist.name}</div>
            </div>
        </ContextMenu>
    )
}
