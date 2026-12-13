// Pacotes de episódios (temporada/série inteira num torrent só): pedido do player
// para outro episódio do mesmo pacote e qual é o próximo.

import { api } from "./tauri";
import type { PackEpisode, PlayerLaunch, PlayerSource } from "../types/player";

/** Mais de uma temporada (sem contar extras) → os rótulos mostram "T2 · …". */
export function isMultiSeason(list: PackEpisode[]): boolean {
  return new Set(list.filter((e) => !e.extra).map((e) => e.season ?? 0)).size > 1;
}

/** "Episódio 05", "T2 · Episódio 01" ou o nome do arquivo (extras e sem número). */
export function packEpisodeLabel(ep: PackEpisode, pt: boolean, multiSeason: boolean): string {
  if (ep.episode == null || ep.extra) return ep.name.replace(/\.[^.]+$/, "");
  const word = pt ? "Episódio" : "Episode";
  const n = String(ep.episode).padStart(2, "0");
  return multiSeason && ep.season != null ? `${pt ? "T" : "S"}${ep.season} · ${word} ${n}` : `${word} ${n}`;
}

/** O arquivo do pacote que está tocando (magnet/P2P com `fileId`). */
export function packFileOf(src: PlayerSource): number | null {
  return src.kind !== "file" && src.fileId != null ? src.fileId : null;
}

function packSource(src: PlayerSource, ep: PackEpisode): PlayerSource | null {
  if (src.kind === "magnet") return { kind: "magnet", magnet: src.magnet, episode: ep.episode, fileId: ep.fileId };
  if (src.kind === "p2p") return { kind: "p2p", torrentId: src.torrentId, infoHash: src.infoHash ?? null, fileId: ep.fileId };
  return null;
}

/** Pedido do player para o episódio `ep` do mesmo pacote de `base`. */
export function packLaunch(base: PlayerLaunch, ep: PackEpisode, pt: boolean, multiSeason: boolean): PlayerLaunch | null {
  const source = packSource(base.source, ep);
  if (!source) return null;
  const n = ep.extra ? null : ep.episode;
  // Mesma chave de progresso do episódio avulso (o progresso não se perde entre torrents).
  const animeKey = base.progressKey.match(/^(anime:[^:]+):ep:/);
  const seriesKey = base.progressKey.match(/^(series:[^:]+):s(\d+|null)/);
  let progressKey = `${base.groupKey ?? base.progressKey}:file:${ep.fileId}`;
  if (n != null && animeKey) progressKey = `${animeKey[1]}:ep:${n}`;
  else if (n != null && seriesKey) progressKey = `${seriesKey[1]}:s${ep.season ?? seriesKey[2]}:e${n}`;
  const unit = base.watchedUnit && n != null ? { ...base.watchedUnit, unitId: String(n), unitNumber: n, unitLabel: `EP ${n}` } : null;
  const onLib = base.onLibraryEntryUpdated;
  return {
    source,
    title: base.title,
    subtitle: packEpisodeLabel(ep, pt, multiSeason),
    coverUrl: base.coverUrl,
    progressKey,
    malId: base.malId,
    episode: n,
    startAt: null,
    subtitleTrack: base.subtitleTrack
      ? { ...base.subtitleTrack, season: ep.season ?? base.subtitleTrack.season, episode: n }
      : base.subtitleTrack,
    category: base.category,
    groupKey: base.groupKey,
    watchedUnit: unit,
    keepTarget: base.keepTarget ? { ...base.keepTarget, episodeLabel: n != null ? `EP ${n}` : null, episodeNumber: n } : null,
    onWatched: unit
      ? () => {
          void api
            .libraryToggleUnit(unit)
            .then((e) => onLib?.(e))
            .catch(() => {});
        }
      : undefined,
    onLibraryEntryUpdated: onLib,
  };
}

/** Próximo episódio (sem extras) depois do arquivo atual; se o atual é extra, o próximo extra. */
export function nextInPack(list: PackEpisode[], currentFileId: number): PackEpisode | null {
  const i = list.findIndex((e) => e.fileId === currentFileId);
  if (i < 0) return null;
  const extraNow = list[i].extra;
  return list.slice(i + 1).find((e) => e.extra === extraNow) ?? null;
}
