import classes from "./StatsGeneric.module.scss";
import { useEffect, useMemo, useState } from "react";

// const filterDummy = (item: any, query: string) => true

type StatsGenericProps<T> = {
  loadFn: (from: number, to: number, limit: number) => Promise<T[]>
  Row: React.ComponentType<{ item: T; max: number; idd: number; position: number }>
  getValue: (item: T) => number
  period: number
  setPeriod: (period: number) => void
  refreshLabel?: string
  highlightId?: number|undefined,
  filterFunction?: (item: T, query: string) => boolean,
  reloadKey?: number
}

// T is ArtistStat, for example
// Row is StatsArtistRow
// getValue computes max
export function StatsGeneric<T>({
  loadFn,
  Row,
  getValue,
  period,
  setPeriod,
  refreshLabel = "Refresh",
  highlightId = undefined,
  filterFunction = undefined,
  reloadKey = 0
}: StatsGenericProps<T>) {
    const [stats, setStats] = useState<T[]>([])
    const [topLimit, setTopLimit] = useState(25)
    const [search, setSearch] = useState('')

    const load = async () => {
        const s = await loadFn(period, 0, topLimit)
        setStats(s)
        console.log('updated stats', s)
    }

    useEffect(() => { load(); }, [period, topLimit, highlightId, reloadKey]);

    const scrollToHighlight = () => {
        if (highlightId === undefined) return;
        // let rowEl = document.querySelector(`.row-id-${playingId}`);
        // let idx = stats.findIndex(el => el.id === highlightId)
        // if (idx > -1) {
        let rowEl = document.querySelector(`.id-${highlightId}`);
        rowEl?.scrollIntoView({ behavior: 'smooth', block: 'center' });
        // } else {
        //    console.log('Playing song not found in list', highlightId)
        // }
    }

    const filteredItems = useMemo(() => {
        return stats
            .map((item, index) => ({ item, index }))
            .filter(({ item }) => filterFunction ? filterFunction(item, search) : true)
    }, [stats, search, filterFunction])

    // let full = artistStats.reduce((acc: number, v: any) => acc + v.listened_time, 0)
    let max = stats.reduce((acc: number, v: T) => Math.max(acc, getValue(v)), 0)

    console.log('StatsGeneric updated')
    return (
        <div className={classes.artistStats}>
            <div className={classes.controls}>
                <span>
                    <a onClick={load}>&#8635; {refreshLabel}</a>
                    { highlightId ? <a onClick={scrollToHighlight}>&#9658; Scroll to current</a> : null }
                </span>
                <span>
                    <a onClick={() => setPeriod(0)} className={classes.trSelector + (period === 0 ? (' '+classes.trActive) : '')}>Today</a>
                    <a onClick={() => setPeriod(-6)} className={classes.trSelector + (period === -6 ? (' '+classes.trActive) : '')}>Last 7d</a>
                    <a onClick={() => setPeriod(-30)} className={classes.trSelector + (period === -30 ? (' '+classes.trActive) : '')}>Last 30d</a>
                    <a onClick={() => setPeriod(-1000000)} className={classes.trSelector + (period === -1000000 ? (' '+classes.trActive) : '')}>Forever</a>
                </span>
                <span>
                    <a onClick={() => setTopLimit(10)} className={classes.trSelector + (topLimit === 10 ? (' '+classes.trActive) : '')}>Top10</a>
                    <a onClick={() => setTopLimit(25)} className={classes.trSelector + (topLimit === 25 ? (' '+classes.trActive) : '')}>Top25</a>
                    <a onClick={() => setTopLimit(50)} className={classes.trSelector + (topLimit === 50 ? (' '+classes.trActive) : '')}>Top50</a>
                    <a onClick={() => setTopLimit(100)} className={classes.trSelector + (topLimit === 100 ? (' '+classes.trActive) : '')}>Top100</a>
                </span>
                {filterFunction ? <input type="text" placeholder="Filter" value={search} onChange={e => {setSearch(e.target.value)}} /> : null}
            </div>
            <div className={classes.lst}>
                {filteredItems.map(({ item, index }) =>
                    <Row key={index} item={item} max={max} idd={index} position={index + 1} />
                )}
            </div>
        </div>
    )
}
