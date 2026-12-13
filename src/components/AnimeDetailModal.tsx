import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  PlayCircle,
  ArrowDownToLine,
  CalendarClock,
  Check,
  CheckCircle2,
  ExternalLink,
  FolderCheck,
  FolderDown,
  FolderOpen,
  Loader2,
  Play,
  RefreshCw,
  Search,
  Star,
  Users,
  X,
} from "lucide-react";
import {
  localizeFormat,
  localizeGenre,
  localizeSeasonLabel,
  localizeSource,
  localizeStatus,
  localizeWeekday,
  uiCopy,
  type AppLanguage,
} from "../lib/i18n";
import { api, canonicalShortlinkKey, toCachedCoverUrl } from "../lib/tauri";
import type {
  CatalogMediaItem,
  CustomList,
  DownloadFormatLink,
  ExternalTorrentItem,
  LibraryEntry,
  ShortlinkProgressEvent,
  UnifiedAnimeHub,
  UpsertEntryInput,
} from "../types/anime";
import type { PlayerLaunch, PlayerSource, WatchedUnit } from "../types/player";
import { PackPicker } from "./player/PackPicker";
import { isMultiSeason, packEpisodeLabel } from "../lib/pack";
import { AnimeCard } from "./AnimeCard";
import { MediaLibraryControls } from "./MediaLibraryControls";

interface AnimeDetailModalProps {
  lang: AppLanguage;
  open: boolean;
  previewItem: CatalogMediaItem | null;
  hub: UnifiedAnimeHub | null;
  loading: boolean;
  batchDownloading: boolean;
  error: string | null;
  progressMap: Record<string, ShortlinkProgressEvent>;
  openingLinkIds: Set<string>;
  onClose: () => void;
  onRefresh: () => void;
  onSelectAnime: (item: CatalogMediaItem) => void;
  onOpenExternalUrl: (url: string) => void;
  onOpenLocalFolder: (path: string) => void;
  onToggleAutoSync: (hub: UnifiedAnimeHub, nextEnabled: boolean) => void;
  onDownloadDarkMahouEpisode: (
    link: DownloadFormatLink,
    episodeTitle: string,
    episodeNumber: number | null,
    animeTitle: string,
    coverUrl: string,
    exactTargetFolder: string | null,
  ) => void;
  onDownloadNyaaTorrent: (
    item: ExternalTorrentItem,
    animeTitle: string,
    coverUrl: string,
    exactTargetFolder: string | null,
  ) => void;
  onDownloadFullSeason: (
    hub: UnifiedAnimeHub | null,
    preview: CatalogMediaItem | null,
    preferredCodec: string,
  ) => void;
  libraryEntry?: LibraryEntry | null;
  customLists?: CustomList[];
  autoSave?: boolean;
  onToggleAutoSave?: (next: boolean) => void;
  onLibraryEntryUpdated?: (entry: LibraryEntry) => void;
  onLibraryEntryRemoved?: (entryKey: string) => void;
  onCreateList?: (name: string) => Promise<CustomList | null>;
  /** Abre o player embutido (stream do torrent ou arquivo já baixado). */
  onWatch?: (launch: PlayerLaunch) => void;
}

export function AnimeDetailModal({
  lang,
  open,
  previewItem,
  hub,
  loading,
  batchDownloading,
  error,
  progressMap,
  openingLinkIds,
  onClose,
  onRefresh,
  onSelectAnime,
  onOpenExternalUrl,
  onOpenLocalFolder,
  onToggleAutoSync,
  onDownloadDarkMahouEpisode,
  onDownloadNyaaTorrent,
  onDownloadFullSeason,
  libraryEntry = null,
  customLists = [],
  autoSave = true,
  onToggleAutoSave,
  onLibraryEntryUpdated,
  onLibraryEntryRemoved,
  onCreateList,
  onWatch,
}: AnimeDetailModalProps) {
  const t = uiCopy(lang);
  const [sourceFilter, setSourceFilter] = useState<"all" | "episodes" | "torrents">("all");
  const [ptOnlyTorrents, setPtOnlyTorrents] = useState(true);
  const [epSearch, setEpSearch] = useState("");
  const [codecFilter, setCodecFilter] = useState("Todos");
  const [showWatchedGrid, setShowWatchedGrid] = useState(false);
  const [epChunkPage, setEpChunkPage] = useState(0);
  /** Pacote (temporada/série inteira) esperando a escolha do episódio. */
  const [packPick, setPackPick] = useState<{ magnet: string; item: ExternalTorrentItem } | null>(null);

  const media = hub?.media ?? previewItem;

  useEffect(() => {
    setSourceFilter("all");
    setEpSearch("");
    setCodecFilter("Todos");
    setPtOnlyTorrents(true);
  }, [media?.anilistId]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const downloadedSet = useMemo(
    () => new Set<number>(hub?.downloadedEpisodes ?? []),
    [hub?.downloadedEpisodes],
  );

  const availableCodecs = useMemo(() => {
    const set = new Set<string>();
    for (const ep of hub?.darkmahouEpisodes ?? []) {
      for (const l of ep.links) set.add(l.codecTag);
    }
    for (const item of hub?.nyaaTorrents ?? []) {
      if (item.codecTag) set.add(item.codecTag);
    }
    return ["Todos", ...Array.from(set)];
  }, [hub]);

  const filteredEpisodes = useMemo(() => {
    const list = hub?.darkmahouEpisodes ?? [];
    const q = epSearch.trim().toLowerCase();
    return list
      .map((ep) => ({
        ...ep,
        links:
          codecFilter === "Todos"
            ? ep.links
            : ep.links.filter((l) => l.codecTag === codecFilter),
      }))
      .filter((ep) => {
        if (ep.links.length === 0) return false;
        if (!q) return true;
        return ep.title.toLowerCase().includes(q);
      });
  }, [hub, codecFilter, epSearch]);

  const filteredTorrents = useMemo(() => {
    const list = hub?.nyaaTorrents ?? [];
    const q = epSearch.trim().toLowerCase();
    return list.filter((item) => {
      if (ptOnlyTorrents && !item.isPtBr && (hub?.ptBrTorrentCount ?? 0) > 0) {
        return false;
      }
      if (codecFilter !== "Todos" && item.codecTag !== codecFilter) {
        return false;
      }
      if (q && !item.title.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
  }, [hub, ptOnlyTorrents, codecFilter, epSearch]);

  if (!media) return null;

  const bannerImage = media.bannerUrl || media.coverUrl;
  const displayScore = hub?.malScore || media.score;
  const primaryTitle =
    lang === "en" && media.titleEnglish ? media.titleEnglish : media.displayTitle;
  const secondaryTitle =
    lang === "en"
      ? media.titleRomaji !== primaryTitle
        ? media.titleRomaji
        : null
      : media.titleEnglish &&
          media.titleEnglish.toLowerCase() !== primaryTitle.toLowerCase()
        ? media.titleEnglish
        : null;

  const activeSynopsis = hub
    ? lang === "en"
      ? hub.synopsisEn
      : hub.synopsisPt
    : media.synopsis;

  const haveCount = hub?.downloadedEpisodes.length ?? 0;
  const missingCount = hub?.missingEpisodes.length ?? 0;

  // --- Player embutido: monta o pedido (stream do torrent ou arquivo local) ---
  const buildLaunch = (source: PlayerSource, ep: number | null, item?: ExternalTorrentItem): PlayerLaunch => {
    const pt = lang === "pt-BR";
    // Marcar o episódio na biblioteca ao passar de 90% (também ao retomar pelo "Continuar assistindo").
    const watchedUnit: WatchedUnit | null =
      ep != null
        ? {
            input: {
              entryKey: `anime:${media.anilistId}`,
              mediaKind: "anime",
              title: primaryTitle,
              titleAlt: secondaryTitle ?? null,
              coverUrl: media.coverUrl,
              year: media.seasonYear ? String(media.seasonYear) : null,
              score: displayScore ?? null,
              genres: media.genresPt,
              anilistId: media.anilistId,
              malId: media.malId,
              totalUnits: media.totalEpisodes ?? null,
            },
            unitId: String(ep),
            unitNumber: ep,
            unitLabel: `EP ${ep}`,
            completed: true,
          }
        : null;
    return {
      source,
      title: primaryTitle,
      subtitle: ep != null ? (pt ? `Episódio ${ep}` : `Episode ${ep}`) : (item?.title ?? null),
      coverUrl: media.coverUrl,
      progressKey: `anime:${media.anilistId}:ep:${ep ?? item?.infoHash ?? "x"}`,
      malId: media.malId,
      episode: ep,
      category: "anime",
      groupKey: `anime:${media.anilistId}`,
      watchedUnit,
      onLibraryEntryUpdated,
      keepTarget:
        source.kind === "magnet" && hub
          ? {
              folder: hub.localFolderPath,
              title: media.titleRomaji || media.displayTitle,
              episodeLabel: ep != null ? `EP ${ep}` : null,
              episodeNumber: ep,
              coverUrl: media.coverUrl,
            }
          : null,
      onWatched:
        watchedUnit && onLibraryEntryUpdated
          ? () => {
              void api
                .libraryToggleUnit(watchedUnit)
                .then((u) => onLibraryEntryUpdated(u))
                .catch(() => {});
            }
          : undefined,
      getNext: ep != null ? () => launchForEpisode(ep + 1) : undefined,
    };
  };
  // Episódio `ep`: arquivo da pasta se já baixado, senão o torrent com mais seeders.
  const launchForEpisode = async (ep: number): Promise<PlayerLaunch | null> => {
    if (hub && downloadedSet.has(ep)) {
      const path = await api.playerFindEpisodeFile(hub.localFolderPath, ep).catch(() => null);
      if (path) return buildLaunch({ kind: "file", path }, ep);
    }
    const best = (hub?.nyaaTorrents ?? [])
      .filter((t) => t.episodeNumber === ep && !t.isBatch && (t.magnetUri || t.torrentUrl))
      .sort((a, b) => b.seeders - a.seeders)[0];
    return best ? buildLaunch({ kind: "magnet", magnet: best.magnetUri || best.torrentUrl || "", episode: ep }, ep, best) : null;
  };
  const watchTorrent = async (item: ExternalTorrentItem) => {
    if (!onWatch) return;
    const ep = item.episodeNumber;
    // Pacote (temporada/série inteira) ou sem número: escolher o episódio na lista do torrent.
    if (item.isBatch || ep == null) {
      const magnet = item.magnetUri || item.torrentUrl || "";
      if (magnet) setPackPick({ magnet, item });
      return;
    }
    if (ep != null && hub && downloadedSet.has(ep)) {
      const path = await api.playerFindEpisodeFile(hub.localFolderPath, ep).catch(() => null);
      if (path) return onWatch(buildLaunch({ kind: "file", path }, ep, item));
    }
    onWatch(buildLaunch({ kind: "magnet", magnet: item.magnetUri || item.torrentUrl || "", episode: ep }, ep, item));
  };
  const weekdayLocal = localizeWeekday(media.weekdayPt, lang);
  const isUnreleased = media.rawStatus === "NOT_YET_RELEASED";
  const seasonLabelLocal = localizeSeasonLabel(media.seasonLabelPt, lang);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.2 }}
          onClick={onClose}
          className="fixed inset-0 z-50 flex items-center justify-end bg-black/70 backdrop-blur-md"
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={primaryTitle}
            data-dark-surface="true"
            initial={{ x: 56, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            exit={{ x: 42, opacity: 0 }}
            transition={{ type: "spring", bounce: 0, duration: 0.34 }}
            onClick={(e) => e.stopPropagation()}
            className="relative flex h-full w-full max-w-5xl flex-col overflow-hidden border-l border-white/[0.15] bg-[#080B16]/94 shadow-2xl backdrop-blur-2xl"
          >
            {/* Top Cinema Header */}
            <div className="flex items-center justify-between border-b border-white/[0.1] bg-[#090D1A]/90 px-6 py-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="truncate font-display text-sm font-bold text-[#F8F9FC]">
                    {primaryTitle}
                  </span>
                  {media.titleNative && (
                    <span className="hidden truncate font-jp text-xs text-[#FF6B8B] sm:inline">
                      {media.titleNative}
                    </span>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-2">
                {media.malUrl && (
                  <button
                    type="button"
                    onClick={() => onOpenExternalUrl(media.malUrl!)}
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.06] px-2.5 text-xs font-semibold text-[#C5CBE0] hover:bg-white/[0.12] hover:text-white"
                  >
                    <span>MyAnimeList</span>
                    <ExternalLink className="h-3 w-3" />
                  </button>
                )}

                <button
                  type="button"
                  disabled={loading}
                  onClick={onRefresh}
                  title={t.syncAgain}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-white/[0.12] hover:text-white disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${loading ? "animate-spin text-[#FF2E63]" : ""}`}
                  />
                </button>

                <button
                  type="button"
                  aria-label={t.close}
                  onClick={onClose}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-[#FF2E63] hover:text-white"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            {/* Scrollable Hub Content */}
            <div className="flex-1 overflow-y-auto">
              {/* Panoramic Banner Stage */}
              <div className="relative overflow-hidden border-b border-white/[0.1]">
                <div className="relative h-48 w-full sm:h-60">
                  <img
                    src={
                      toCachedCoverUrl(bannerImage, {
                        title: primaryTitle,
                        kind: "anime",
                      }) || bannerImage
                    }
                    alt=""
                    aria-hidden="true"
                    className="h-full w-full object-cover object-center opacity-75 saturate-[1.18]"
                  />
                  <div
                    className="absolute inset-0"
                    style={{
                      background:
                        "linear-gradient(180deg, rgba(8, 11, 22, 0.22) 0%, rgba(8, 11, 22, 0.78) 72%, rgba(8, 11, 22, 0.98) 100%)",
                    }}
                  />
                </div>

                <div className="relative z-10 -mt-24 flex flex-col gap-6 px-6 pb-6 sm:flex-row sm:px-8">
                  <div className="anime-poster-frame h-60 w-40 shrink-0 overflow-hidden bg-[#101526] ring-1 ring-white/25 shadow-2xl">
                    <img
                      src={
                        toCachedCoverUrl(media.coverUrl, {
                          title: primaryTitle,
                          kind: "anime",
                        }) || media.coverUrl
                      }
                      alt={primaryTitle}
                      className="h-full w-full object-cover"
                    />
                  </div>

                  <div className="min-w-0 flex-1 space-y-3 pt-2 sm:pt-8">
                    <div className="flex flex-wrap items-center gap-2 text-xs">
                      {displayScore && (
                        <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#0D1324]/90 px-2.5 py-1 font-mono font-semibold text-white">
                          <Star className="h-3.5 w-3.5 fill-[#FBBF24] text-[#FBBF24]" />
                          {displayScore}
                          {hub?.malRank ? ` · #${hub.malRank} MAL` : ""}
                        </span>
                      )}

                      <span
                        className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 font-semibold ${
                          isUnreleased
                            ? "bg-[#F59E0B] font-bold text-[#090B12]"
                            : "bg-[#FF2E63]/90 text-white"
                        }`}
                      >
                        {isUnreleased && <CalendarClock className="h-3.5 w-3.5" />}
                        {isUnreleased
                          ? t.notReleasedBadge
                          : localizeStatus(media.statusPt, lang)}
                      </span>

                      <span className="rounded-md border border-white/15 bg-[#0D1324]/85 px-2.5 py-1 text-[#D5DCF0]">
                        {localizeFormat(media.formatPt, lang)}
                      </span>

                      {media.totalEpisodes && (
                        <span className="rounded-md border border-white/15 bg-[#0D1324]/85 px-2.5 py-1 font-mono text-[#D5DCF0]">
                          {t.episodesTotal(media.totalEpisodes)}
                        </span>
                      )}

                      {media.studio && (
                        <span className="rounded-md border border-white/15 bg-[#0D1324]/85 px-2.5 py-1 text-[#D5DCF0]">
                          {media.studio}
                        </span>
                      )}

                      {hub?.sourcePt && (
                        <span className="rounded-md border border-white/12 bg-[#0D1324]/75 px-2.5 py-1 text-[#9DA6C2]">
                          {t.sourcePrefix} {localizeSource(hub.sourcePt, lang)}
                        </span>
                      )}
                    </div>

                    <div>
                      <h2
                        title={primaryTitle}
                        className="line-clamp-2 font-display text-2xl font-extrabold tracking-tight text-white sm:text-3xl"
                      >
                        {primaryTitle}
                      </h2>
                      {secondaryTitle && (
                        <p className="mt-0.5 line-clamp-1 text-sm text-[#9DA6C2]">
                          {secondaryTitle}
                        </p>
                      )}
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                      {weekdayLocal && media.airingTimeBrt && (
                        <div className="inline-flex items-center gap-2 rounded-lg border border-[#FF2E63]/35 bg-[#FF2E63]/12 px-3 py-1.5 text-xs font-medium text-[#FFD1DC]">
                          <span>
                            {t.nextEpisodeBanner(
                              media.nextEpisode,
                              weekdayLocal,
                              media.airingTimeBrt,
                            )}
                          </span>
                        </div>
                      )}

                      {hub && haveCount > 0 && (
                        <button
                          type="button"
                          onClick={() => onOpenLocalFolder(hub.localFolderPath)}
                          className="inline-flex cursor-pointer items-center gap-2 rounded-lg border border-[#10B981]/40 bg-[#10B981]/14 px-3 py-1.5 text-xs font-semibold text-[#6EE7B7] hover:bg-[#10B981]/22"
                        >
                          <FolderOpen className="h-3.5 w-3.5" />
                          <span>
                            {t.folderStatusSummary(haveCount, missingCount)}
                          </span>
                        </button>
                      )}
                    </div>

                    {/* Primary Full-Season / Missing-Only CTA + Auto-Download Switch + Trailer */}
                    <div className="flex flex-wrap items-center gap-2.5 pt-1">
                      <button
                        type="button"
                        disabled={batchDownloading}
                        onClick={() =>
                          onDownloadFullSeason(hub, media, codecFilter)
                        }
                        className="anime-btn-crimson h-11 px-5 text-sm"
                      >
                        {batchDownloading ? (
                          <Loader2 className="h-4 w-4 animate-spin" />
                        ) : (
                          <FolderDown className="h-4 w-4" strokeWidth={2.1} />
                        )}
                        <span>
                          {batchDownloading
                            ? t.preparingFolder
                            : haveCount > 0 && missingCount > 0
                              ? t.downloadMissingCta(missingCount)
                              : t.downloadFullCta}
                        </span>
                      </button>

                      {hub && (
                        <button
                          type="button"
                          onClick={() =>
                            onToggleAutoSync(hub, !hub.autoSyncEnabled)
                          }
                          className={
                            hub.autoSyncEnabled
                              ? "anime-btn-ivory h-11 px-4 text-xs"
                              : "anime-btn-ghost h-11 px-4 text-xs"
                          }
                        >
                          <FolderCheck className="h-4 w-4" strokeWidth={2} />
                          <span>
                            {hub.autoSyncEnabled
                              ? t.autoDownloadToggleOn
                              : t.autoDownloadToggleOff}
                          </span>
                        </button>
                      )}

                      {media.trailerUrl && (
                        <button
                          type="button"
                          onClick={() => onOpenExternalUrl(media.trailerUrl!)}
                          className="anime-btn-ghost h-11 px-4 text-sm"
                        >
                          <Play className="h-4 w-4 fill-current" />
                          <span>{t.watchTrailer}</span>
                        </button>
                      )}
                    </div>
                  </div>
                </div>
              </div>

              {/* Body Sections */}
              <div className="space-y-7 p-6 sm:p-8">
                <section className="space-y-3">
                  {media.genresPt.length > 0 && (
                    <div className="flex flex-wrap gap-1.5">
                      {media.genresPt.map((g) => (
                        <span
                          key={g}
                          className="rounded-md border border-white/12 bg-white/[0.06] px-2.5 py-1 text-xs font-medium text-[#E2E6F3]"
                        >
                          {localizeGenre(g, lang)}
                        </span>
                      ))}
                    </div>
                  )}

                  <p className="max-w-4xl text-sm leading-relaxed text-[#D5DCF0]">
                    {activeSynopsis || "..."}
                  </p>
                </section>

                {/* Favorites, Custom Lists & Watched Episodes Tracker */}
                {onLibraryEntryUpdated && onToggleAutoSave && onCreateList && (() => {
                  const totalEpCount = Math.max(
                    media.totalEpisodes ?? 0,
                    media.nextEpisode ? media.nextEpisode - 1 : 0,
                    hub?.darkmahouEpisodes.length ?? 0,
                  );
                  const animeEntryInput: UpsertEntryInput = {
                    entryKey: `anime:${media.anilistId}`,
                    mediaKind: "anime",
                    title: primaryTitle,
                    titleAlt: secondaryTitle ?? null,
                    coverUrl: media.coverUrl,
                    year: media.seasonYear ? String(media.seasonYear) : null,
                    score: displayScore ?? null,
                    genres: media.genresPt,
                    anilistId: media.anilistId,
                    malId: media.malId,
                    totalUnits: totalEpCount > 0 ? totalEpCount : null,
                  };
                  const watchedSet = new Set(libraryEntry?.completedUnits ?? []);
                  const chunkSize = 100;
                  const chunkStart = epChunkPage * chunkSize + 1;
                  const chunkEnd = Math.min(totalEpCount, chunkStart + chunkSize - 1);

                  return (
                    <section className="space-y-3">
                      <MediaLibraryControls
                        lang={lang}
                        entryInput={animeEntryInput}
                        entry={libraryEntry}
                        customLists={customLists}
                        autoSave={autoSave}
                        onToggleAutoSave={onToggleAutoSave}
                        onEntryUpdated={onLibraryEntryUpdated}
                        onEntryRemoved={onLibraryEntryRemoved}
                        onCreateList={onCreateList}
                        onMarkAllCompleted={async () => {
                          const count = Math.max(totalEpCount, 1);
                          const ids = Array.from({ length: count }, (_, i) =>
                            String(i + 1),
                          );
                          const updated = await api.libraryMarkUnitsBatch({
                            input: animeEntryInput,
                            unitIds: ids,
                            markCompleted: true,
                            markStatusCompleted: true,
                          });
                          onLibraryEntryUpdated(updated);
                        }}
                        markAllLabel={t.markAllWatched}
                        unitLabelPlural={lang === "pt-BR" ? "eps" : "eps"}
                        accent="crimson"
                      />

                      {totalEpCount > 0 && (
                        <div className="rounded-xl border border-white/10 bg-[#0B1020]/75 p-3">
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <button
                              type="button"
                              onClick={() => setShowWatchedGrid((v) => !v)}
                              className="inline-flex cursor-pointer items-center gap-2 text-xs font-bold text-[#E2E6F3] hover:text-white"
                            >
                              <Check className="h-3.5 w-3.5 text-[#10B981]" />
                              <span>
                                {lang === "pt-BR"
                                  ? `Marcar Episódios Assistidos 1 por 1 (${watchedSet.size}/${totalEpCount})`
                                  : `Check Watched Episodes 1 by 1 (${watchedSet.size}/${totalEpCount})`}
                              </span>
                              <span className="text-[11px] text-[#9DA6C2]">
                                {showWatchedGrid ? "▲" : "▼"}
                              </span>
                            </button>

                            {showWatchedGrid && totalEpCount > chunkSize && (
                              <div className="flex flex-wrap gap-1">
                                {Array.from(
                                  { length: Math.ceil(totalEpCount / chunkSize) },
                                  (_, c) => (
                                    <button
                                      key={c}
                                      type="button"
                                      onClick={() => setEpChunkPage(c)}
                                      className={`cursor-pointer rounded px-2 py-0.5 font-mono text-[10.5px] font-bold ${
                                        epChunkPage === c
                                          ? "bg-[#FF2E63] text-white"
                                          : "bg-white/[0.06] text-[#9DA6C2] hover:text-white"
                                      }`}
                                    >
                                      {c * chunkSize + 1}-
                                      {Math.min(totalEpCount, (c + 1) * chunkSize)}
                                    </button>
                                  ),
                                )}
                              </div>
                            )}
                          </div>

                          {showWatchedGrid && (
                            <div className="mt-3 grid grid-cols-6 gap-1.5 sm:grid-cols-10 md:grid-cols-12">
                              {Array.from(
                                { length: Math.max(0, chunkEnd - chunkStart + 1) },
                                (_, i) => chunkStart + i,
                              ).map((epNum) => {
                                const key = String(epNum);
                                const done = watchedSet.has(key);
                                return (
                                  <button
                                    key={epNum}
                                    type="button"
                                    onClick={async () => {
                                      const updated = await api.libraryToggleUnit({
                                        input: animeEntryInput,
                                        unitId: key,
                                        unitNumber: epNum,
                                        unitLabel: `EP ${epNum}`,
                                        completed: !done,
                                      });
                                      onLibraryEntryUpdated(updated);
                                    }}
                                    className={`flex h-8 cursor-pointer items-center justify-center gap-0.5 rounded-lg border font-mono text-[11px] font-bold transition-colors ${
                                      done
                                        ? "border-[#10B981] bg-[#10B981]/25 text-[#6EE7B7]"
                                        : "border-white/10 bg-[#070B16] text-[#9DA6C2] hover:border-white/30 hover:text-white"
                                    }`}
                                  >
                                    {done && <Check className="h-3 w-3" />}
                                    <span>{epNum}</span>
                                  </button>
                                );
                              })}
                            </div>
                          )}
                        </div>
                      )}
                    </section>
                  );
                })()}

                {/* Related Seasons / Movies Timeline */}
                {hub && hub.relations.length > 0 && (
                  <section className="space-y-3">
                    <h3 className="font-display text-base font-bold text-white">
                      {t.relatedSeasons}
                    </h3>
                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
                      {hub.relations.map((rel) => (
                        <button
                          key={`${rel.relationPt}-${rel.media.anilistId}`}
                          type="button"
                          onClick={() => onSelectAnime(rel.media)}
                          className="yozora-panel flex cursor-pointer items-center gap-3 rounded-xl p-2.5 text-left transition-colors hover:border-[#FF2E63]/60"
                        >
                          <img
                            src={rel.media.coverUrl}
                            alt={rel.media.displayTitle}
                            className="h-16 w-12 shrink-0 rounded-lg object-cover"
                          />
                          <div className="min-w-0 flex-1">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <span className="text-[11px] font-semibold text-[#FF6B8B]">
                                {rel.relationPt}
                              </span>
                              {rel.media.rawStatus === "NOT_YET_RELEASED" && (
                                <span className="inline-flex items-center gap-0.5 rounded bg-[#F59E0B] px-1.5 py-0.5 text-[9.5px] font-extrabold text-[#090B12]">
                                  <CalendarClock className="h-2.5 w-2.5" />
                                  {t.notReleasedShort}
                                </span>
                              )}
                            </div>
                            <div className="truncate font-display text-xs font-bold text-white">
                              {lang === "en" && rel.media.titleEnglish
                                ? rel.media.titleEnglish
                                : rel.media.displayTitle}
                            </div>
                            <div className="mt-0.5 text-[11px] text-[#9DA6C2]">
                              {localizeFormat(rel.media.formatPt, lang)} ·{" "}
                              {rel.media.rawStatus === "NOT_YET_RELEASED"
                                ? t.notReleasedBadge
                                : localizeStatus(rel.media.statusPt, lang)}
                            </div>
                          </div>
                        </button>
                      ))}
                    </div>
                  </section>
                )}

                {/* Unreleased Anime Notice Banner */}
                {isUnreleased && (
                  <div className="flex items-start gap-3 rounded-xl border border-[#F59E0B]/50 bg-[#F59E0B]/14 p-4 text-xs text-[#FEF3C7]">
                    <CalendarClock className="mt-0.5 h-5 w-5 shrink-0 text-[#FBBF24]" />
                    <div className="space-y-1">
                      <div className="font-display text-sm font-bold text-[#FDE68A]">
                        {t.notReleasedBadge}
                        {seasonLabelLocal ? ` · ${seasonLabelLocal}` : ""}
                      </div>
                      <p className="leading-relaxed text-[#FDE68A]/90">
                        {t.notReleasedAnimeDesc}
                      </p>
                    </div>
                  </div>
                )}

                {/* Unified Episode & Torrent Downloads */}
                <section className="space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                      <h3 className="font-display text-lg font-bold text-white">
                        {t.availableDownloads}
                      </h3>
                      <p className="text-xs text-[#9DA6C2]">
                        {t.downloadsSubtitle}
                      </p>
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                      {(
                        [
                          { id: "all", label: t.tabAll },
                          ...(lang === "en" && (hub?.darkmahouEpisodes.length ?? 0) === 0
                            ? []
                            : [
                                {
                                  id: "episodes" as const,
                                  label: t.tabDirectEpisodes(
                                    hub?.darkmahouEpisodes.length ?? 0,
                                  ),
                                },
                              ]),
                          {
                            id: "torrents",
                            label: t.tabTorrents(hub?.nyaaTorrents.length ?? 0),
                          },
                        ] as const
                      ).map((tab) => (
                        <button
                          key={tab.id}
                          type="button"
                          onClick={() => setSourceFilter(tab.id)}
                          className={`anime-tab-chip cursor-pointer px-3 py-1.5 text-xs font-semibold ${
                            sourceFilter === tab.id
                              ? "bg-[#FF2E63] text-white"
                              : "bg-white/[0.07] text-[#C5CBE0] hover:bg-white/[0.14] hover:text-white"
                          }`}
                        >
                          {tab.label}
                        </button>
                      ))}
                    </div>
                    {hub?.sourcesPending && (
                      <div className="flex items-center gap-2 text-xs text-[#9DA6C2]">
                        <span className="inline-block h-3 w-3 animate-spin rounded-full border-2 border-white/20 border-t-[#FF2E63]" />
                        {lang === "en"
                          ? "Looking for torrents, MAL score and more sources…"
                          : "Buscando torrents, nota MAL e mais fontes…"}
                      </div>
                    )}
                  </div>

                  {/* Filter Row */}
                  <div className="flex flex-wrap items-center gap-2.5">
                    <div className="relative min-w-[210px] flex-1">
                      <Search className="pointer-events-none absolute top-1/2 left-3 z-10 h-3.5 w-3.5 -translate-y-1/2 text-[#858EA8]" />
                      <input
                        type="text"
                        value={epSearch}
                        onChange={(e) => setEpSearch(e.target.value)}
                        placeholder={t.filterEpisodePlaceholder}
                        className="h-9 w-full rounded-lg border border-white/15 bg-[#0C1020]/85 pr-3 pl-9 text-xs text-white placeholder-[#858EA8]"
                      />
                    </div>

                    {availableCodecs.length > 2 && (
                      <select
                        value={codecFilter}
                        onChange={(e) => setCodecFilter(e.target.value)}
                        className="h-9 rounded-lg border border-white/15 bg-[#0C1020] px-3 text-xs font-medium text-white"
                      >
                        {availableCodecs.map((c) => (
                          <option key={c} value={c}>
                            {c === "Todos"
                              ? `${t.qualityPrefix} ${t.autoQualityLabel}`
                              : `${t.qualityPrefix} ${c}`}
                          </option>
                        ))}
                      </select>
                    )}

                    {(hub?.ptBrTorrentCount ?? 0) > 0 && (
                      <button
                        type="button"
                        onClick={() => setPtOnlyTorrents((v) => !v)}
                        className={`h-9 cursor-pointer rounded-lg border px-3 text-xs font-semibold transition-colors ${
                          ptOnlyTorrents
                            ? "border-[#10B981]/50 bg-[#10B981]/15 text-[#6EE7B7]"
                            : "border-white/15 bg-white/[0.05] text-[#C5CBE0]"
                        }`}
                      >
                        {t.prioritizePtBr(hub?.ptBrTorrentCount ?? 0)}
                      </button>
                    )}
                  </div>

                  {loading && (
                    <div className="yozora-panel flex items-center gap-3 rounded-xl p-5 text-sm text-[#D5DCF0]">
                      <Loader2 className="h-5 w-5 animate-spin text-[#FF2E63]" />
                      <span>{t.syncingTorrents}</span>
                    </div>
                  )}

                  {error && !loading && (
                    <div className="rounded-xl border border-[#FF2E63]/40 bg-[#FF2E63]/12 p-4 text-xs text-[#FFD1DC]">
                      {error}
                    </div>
                  )}

                  {/* 1. DarkMahou Direct Episodes */}
                  {!loading &&
                    (sourceFilter === "all" || sourceFilter === "episodes") &&
                    filteredEpisodes.length > 0 && (
                      <div className="space-y-2">
                        {filteredEpisodes.map((ep) => {
                          const onDisk =
                            ep.episodeNumber !== null &&
                            downloadedSet.has(ep.episodeNumber);
                          return (
                            <div
                              key={ep.title}
                              className="yozora-panel flex flex-col justify-between gap-3 rounded-xl px-4 py-3 sm:flex-row sm:items-center"
                            >
                              <div className="min-w-0">
                                <div className="flex items-center gap-2 font-display text-sm font-semibold text-white">
                                  <span>{ep.title}</span>
                                  {onDisk && (
                                    <span className="inline-flex items-center gap-1 rounded bg-[#10B981]/20 px-1.5 py-0.5 text-[10.5px] font-semibold text-[#6EE7B7]">
                                      <CheckCircle2 className="h-3 w-3" />
                                      {lang === "pt-BR" ? "Já na pasta" : "On disk"}
                                    </span>
                                  )}
                                </div>
                                <div className="text-[11px] text-[#9DA6C2]">
                                  {t.directDownloadPt}
                                </div>
                              </div>

                              <div className="flex flex-wrap items-center gap-2">
                                {ep.links.map((link) => {
                                  const cKey = canonicalShortlinkKey(link.url);
                                  const prog = progressMap[cKey];
                                  const busy =
                                    openingLinkIds.has(link.linkId) ||
                                    Boolean(prog);

                                  return (
                                    <button
                                      key={link.linkId}
                                      type="button"
                                      disabled={busy}
                                      onClick={() =>
                                        onDownloadDarkMahouEpisode(
                                          link,
                                          ep.title,
                                          ep.episodeNumber,
                                          media.titleRomaji || media.displayTitle,
                                          media.coverUrl,
                                          hub && haveCount > 0
                                            ? hub.localFolderPath
                                            : null,
                                        )
                                      }
                                      className="anime-btn-crimson h-9 px-3.5 text-xs"
                                    >
                                      {busy ? (
                                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                      ) : (
                                        <ArrowDownToLine className="h-3.5 w-3.5" />
                                      )}
                                      <span>
                                        {prog
                                          ? t.releasingLink(prog.remainingSeconds)
                                          : `${link.label || link.codecTag}`}
                                      </span>
                                    </button>
                                  );
                                })}
                                {onWatch &&
                                  (() => {
                                    // Assistir: usa o primeiro link deste episódio com magnet já resolvido.
                                    const ready = ep.links.find((l) => l.savedMagnet);
                                    if (!ready?.savedMagnet) return null;
                                    return (
                                      <button
                                        type="button"
                                        onClick={() =>
                                          onWatch(
                                            buildLaunch(
                                              { kind: "magnet", magnet: ready.savedMagnet ?? "", episode: ep.episodeNumber },
                                              ep.episodeNumber,
                                            ),
                                          )
                                        }
                                        className="anime-btn-ivory h-9 px-3.5 text-xs"
                                        title={lang === "pt-BR" ? "Assistir agora sem baixar" : "Watch now without downloading"}
                                      >
                                        <PlayCircle className="h-3.5 w-3.5" />
                                        <span>{lang === "pt-BR" ? "Assistir" : "Watch"}</span>
                                      </button>
                                    );
                                  })()}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}

                  {/* 2. Nyaa.si + NekoBT High-Seeder Torrents */}
                  {!loading &&
                    (sourceFilter === "all" || sourceFilter === "torrents") &&
                    filteredTorrents.length > 0 && (
                      <div className="space-y-2">
                        {filteredTorrents.slice(0, 48).map((item) => {
                          const onDisk =
                            item.episodeNumber !== null &&
                            downloadedSet.has(item.episodeNumber);
                          return (
                            <div
                              key={item.id}
                              className="yozora-panel flex flex-col justify-between gap-3 rounded-xl px-4 py-3 sm:flex-row sm:items-center"
                            >
                              <div className="min-w-0 flex-1 space-y-1">
                                <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                                  {item.episodeNumber !== null && (
                                    <span className="rounded bg-white/15 px-1.5 py-0.5 font-mono font-bold text-white">
                                      EP {String(item.episodeNumber).padStart(2, "0")}
                                    </span>
                                  )}
                                  {onDisk && (
                                    <span className="inline-flex items-center gap-1 rounded bg-[#10B981]/20 px-1.5 py-0.5 font-semibold text-[#6EE7B7]">
                                      <CheckCircle2 className="h-3 w-3" />
                                      {lang === "pt-BR" ? "Já na pasta" : "On disk"}
                                    </span>
                                  )}
                                  <span
                                    className={`rounded px-1.5 py-0.5 font-semibold ${
                                      item.isDubbed
                                        ? "bg-[#FBBF24]/20 text-[#FDE68A]"
                                        : item.isPtBr
                                          ? "bg-[#10B981]/20 text-[#6EE7B7]"
                                          : "bg-white/10 text-[#C5CBE0]"
                                    }`}
                                  >
                                    {item.ptStatus}
                                  </span>
                                  {item.isBatch && (
                                    <span className="rounded bg-[#FF2E63]/25 px-1.5 py-0.5 font-semibold text-[#FF9EB5]">
                                      {item.rangeStart && item.rangeEnd
                                        ? `EP ${item.rangeStart}–${item.rangeEnd}`
                                        : t.fullPackBadge}
                                    </span>
                                  )}
                                  <span className="font-mono text-[#9DA6C2]">
                                    {item.sizeLabel}
                                  </span>
                                  <span className="inline-flex items-center gap-1 font-mono font-semibold text-[#6EE7B7]">
                                    <Users className="h-3 w-3" />
                                    {item.seeders} seeders
                                  </span>
                                </div>
                                <div className="truncate text-xs font-medium text-[#F8F9FC]">
                                  {item.title}
                                </div>
                              </div>

                              {onWatch && (item.magnetUri || item.torrentUrl) && (
                                <button
                                  type="button"
                                  onClick={() => void watchTorrent(item)}
                                  className="anime-btn-crimson h-9 shrink-0 px-3.5 text-xs"
                                  title={
                                    lang === "pt-BR"
                                      ? onDisk
                                        ? "Assistir o arquivo já baixado"
                                        : "Assistir agora sem baixar (streaming)"
                                      : onDisk
                                        ? "Watch the downloaded file"
                                        : "Watch now without downloading (streaming)"
                                  }
                                >
                                  <PlayCircle className="h-3.5 w-3.5" />
                                  <span>{lang === "pt-BR" ? "Assistir" : "Watch"}</span>
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() =>
                                  onDownloadNyaaTorrent(
                                    item,
                                    media.titleRomaji || media.displayTitle,
                                    media.coverUrl,
                                    hub && haveCount > 0
                                      ? hub.localFolderPath
                                      : null,
                                  )
                                }
                                className="anime-btn-ivory h-9 shrink-0 px-3.5 text-xs"
                              >
                                <ArrowDownToLine className="h-3.5 w-3.5" />
                                <span>{t.downloadInApp}</span>
                              </button>
                            </div>
                          );
                        })}
                      </div>
                    )}
                </section>

                {/* Characters & Seiyuu */}
                {hub && hub.characters.length > 0 && (
                  <section className="space-y-3">
                    <h3 className="font-display text-base font-bold text-white">
                      {t.charactersTitle}
                    </h3>
                    <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                      {hub.characters.map((ch) => (
                        <div
                          key={ch.id}
                          className="yozora-panel flex items-center gap-2.5 rounded-xl p-2"
                        >
                          <img
                            src={ch.imageUrl}
                            alt={ch.name}
                            loading="lazy"
                            className="h-12 w-12 shrink-0 rounded-lg object-cover"
                          />
                          <div className="min-w-0">
                            <div className="truncate text-xs font-semibold text-white">
                              {ch.name}
                            </div>
                            <div className="truncate text-[10.5px] text-[#FF6B8B]">
                              {ch.rolePt}
                            </div>
                            {ch.voiceActor && (
                              <div className="truncate text-[10.5px] text-[#9DA6C2]">
                                CV: {ch.voiceActor}
                              </div>
                            )}
                          </div>
                        </div>
                      ))}
                    </div>
                  </section>
                )}

                {/* Recommendations */}
                {hub && hub.recommendations.length > 0 && (
                  <section className="space-y-3">
                    <h3 className="font-display text-base font-bold text-white">
                      {t.recommendationsTitle}
                    </h3>
                    <div className="grid grid-cols-2 gap-4 sm:grid-cols-4">
                      {hub.recommendations.slice(0, 4).map((rec, idx) => (
                        <AnimeCard
                          key={rec.anilistId}
                          anime={rec}
                          lang={lang}
                          index={idx}
                          onSelect={onSelectAnime}
                        />
                      ))}
                    </div>
                  </section>
                )}
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
      {open && packPick && (
        <PackPicker
          key="pack-picker"
          lang={lang}
          title={primaryTitle}
          load={() => api.streamPackList(packPick.magnet)}
          sameTorrent={(src) => src.kind === "magnet" && src.magnet === packPick.magnet}
          onPick={(ep, list) => {
            const { magnet, item } = packPick;
            setPackPick(null);
            const n = ep.extra ? null : ep.episode;
            const base = buildLaunch({ kind: "magnet", magnet, episode: n, fileId: ep.fileId }, n, item);
            onWatch?.({ ...base, subtitle: packEpisodeLabel(ep, lang === "pt-BR", isMultiSeason(list)) });
          }}
          onClose={() => setPackPick(null)}
        />
      )}
    </AnimatePresence>
  );
}
