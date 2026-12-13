import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  PlayCircle,
  AlertTriangle,
  ArrowDownToLine,
  Award,
  CalendarClock,
  Check,
  CheckCircle2,
  ExternalLink,
  Film,
  FolderCheck,
  FolderDown,
  FolderOpen,
  Layers,
  Loader2,
  MessageSquareQuote,
  Play,
  RefreshCw,
  ShieldCheck,
  Star,
  Subtitles,
  Tv,
  Users,
  X,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { api, toCachedCoverUrl } from "../lib/tauri";
import type {
  CinemaMediaItem,
  CinemaMetaDetail,
  CinemaTorrentItem,
  CinemaTorrentsSummary,
  CustomList,
  LibraryEntry,
  SeriesFolderStatus,
  UpsertEntryInput,
} from "../types/anime";
import type { PlayerLaunch } from "../types/player";
import { PackPicker } from "./player/PackPicker";
import { isMultiSeason, packEpisodeLabel } from "../lib/pack";
import { MediaLibraryControls } from "./MediaLibraryControls";

interface CinemaDetailModalProps {
  lang: AppLanguage;
  open: boolean;
  previewItem: CinemaMediaItem | null;
  meta: CinemaMetaDetail | null;
  torrentsSummary: CinemaTorrentsSummary | null;
  loadingMeta: boolean;
  loadingTorrents: boolean;
  errorMeta: string | null;
  errorTorrents: string | null;
  selectedSeason: number;
  selectedEpisode: number | null;
  onSelectSeasonEpisode: (season: number, episode: number | null) => void;
  onSelectRelatedTitle: (item: CinemaMediaItem) => void;
  onClose: () => void;
  onRefresh: () => void;
  onOpenExternalUrl: (url: string) => void;
  onOpenLocalFolder: (path: string) => void;
  seriesFolderStatus: SeriesFolderStatus | null;
  seriesBatchDownloading: boolean;
  onDownloadSeriesSeason: (
    media: CinemaMediaItem,
    season: number,
    airedEpisodes: number[],
    autoSubtitlePtbr: boolean,
  ) => Promise<void>;
  onToggleSeriesAutoSync: (
    media: CinemaMediaItem,
    season: number,
    autoSubtitlePtbr: boolean,
    enabled: boolean,
  ) => Promise<void>;
  onDownloadTorrent: (
    item: CinemaTorrentItem,
    media: CinemaMediaItem,
    autoSubtitlePtbr: boolean,
    season: number | null,
    episode: number | null,
  ) => Promise<void>;
  /** Abre o player embutido (stream do torrent). */
  onWatch?: (launch: PlayerLaunch) => void;
  onDownloadSubtitleOnly: (
    media: CinemaMediaItem,
    season: number | null,
    episode: number | null,
  ) => Promise<void>;
  cinemaDownloadDir?: string;
  onChooseCinemaFolder?: () => void;
  libraryEntry?: LibraryEntry | null;
  customLists?: CustomList[];
  autoSave?: boolean;
  onToggleAutoSave?: (next: boolean) => void;
  onLibraryEntryUpdated?: (entry: LibraryEntry) => void;
  onLibraryEntryRemoved?: (entryKey: string) => void;
  onCreateList?: (name: string) => Promise<CustomList | null>;
}

export function CinemaDetailModal({
  lang,
  open,
  previewItem,
  meta,
  torrentsSummary,
  loadingMeta,
  loadingTorrents,
  errorMeta,
  errorTorrents,
  selectedSeason,
  selectedEpisode,
  onSelectSeasonEpisode,
  onSelectRelatedTitle,
  onClose,
  onRefresh,
  onOpenExternalUrl,
  onOpenLocalFolder,
  seriesFolderStatus,
  seriesBatchDownloading,
  onDownloadSeriesSeason,
  onToggleSeriesAutoSync,
  onDownloadTorrent,
  onDownloadSubtitleOnly,
  cinemaDownloadDir,
  onChooseCinemaFolder,
  libraryEntry = null,
  customLists = [],
  autoSave = true,
  onToggleAutoSave,
  onLibraryEntryUpdated,
  onLibraryEntryRemoved,
  onCreateList,
  onWatch,
}: CinemaDetailModalProps) {
  const t = uiCopy(lang);
  const bodyRef = useRef<HTMLDivElement>(null);
  const [audioFilter, setAudioFilter] = useState<"all" | "pt" | "subbed">("all");
  const [hideCam, setHideCam] = useState(false);
  const [autoSubtitle, setAutoSubtitle] = useState(true);
  const [busyId, setBusyId] = useState<string | null>(null);
  /** Pacote de temporada esperando a escolha do episódio. */
  const [packPick, setPackPick] = useState<{ item: CinemaTorrentItem; season: number | null; willGrabSub: boolean } | null>(null);
  const [busySub, setBusySub] = useState(false);

  const media = meta?.media ?? previewItem;

  useEffect(() => {
    setAudioFilter("all");
    setHideCam(false);
    setAutoSubtitle(true);
    if (bodyRef.current) {
      bodyRef.current.scrollTop = 0;
    }
  }, [media?.imdbId]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const seasonEpisodes = useMemo(() => {
    if (!meta) return [];
    return meta.episodes.filter((ep) => ep.season === selectedSeason);
  }, [meta, selectedSeason]);

  const airedSeasonEpisodeNumbers = useMemo(() => {
    const todayIso = new Date(Date.now() - 3 * 3600 * 1000)
      .toISOString()
      .slice(0, 10);
    return seasonEpisodes
      .filter((ep) => !ep.released || ep.released <= todayIso)
      .map((ep) => ep.episode);
  }, [seasonEpisodes]);

  const filteredTorrents = useMemo(() => {
    const list = torrentsSummary?.torrents ?? [];
    return list.filter((item) => {
      if (hideCam && item.isCamOrLowQuality) return false;
      if (audioFilter === "pt" && !item.isDubbedOrDual) return false;
      if (audioFilter === "subbed" && item.isDubbedOrDual) return false;
      return true;
    });
  }, [torrentsSummary?.torrents, hideCam, audioFilter]);

  if (!media) return null;

  const primaryTitle = lang === "en" ? media.titleOriginal : media.titlePt;
  const secondaryTitle =
    media.titleOriginal.toLowerCase() !== media.titlePt.toLowerCase()
      ? lang === "en"
        ? media.titlePt
        : media.titleOriginal
      : null;

  const activeSynopsis = meta
    ? lang === "en"
      ? meta.synopsisEn || meta.synopsisPt
      : meta.synopsisPt || meta.synopsisEn
    : media.synopsis;

  const isSeries = media.mediaType === "series";
  // Pedido do player para um torrent de filme/série (episódio avulso ou escolhido no pacote).
  const cinemaLaunch = (
    item: CinemaTorrentItem,
    season: number | null,
    ep: number | null,
    fileId: number | null,
    grabSub: boolean,
  ): PlayerLaunch => ({
    source: { kind: "magnet", magnet: item.magnetUri ?? "", episode: ep, fileId },
    title: media.titlePt,
    subtitle: isSeries
      ? `${lang === "en" ? "S" : "T"}${season ?? "?"} · E${ep ?? "?"}`
      : media.year
        ? String(media.year)
        : null,
    coverUrl: media.posterUrl,
    progressKey: isSeries
      ? `series:${media.imdbId}${ep == null && fileId != null ? `:file:${fileId}` : `:s${season}:e${ep}`}`
      : `movie:${media.imdbId}`,
    episode: ep,
    category: isSeries ? "series" : "movie",
    groupKey: `${isSeries ? "series" : "movie"}:${media.imdbId}`,
    subtitleTrack: grabSub
      ? {
          imdbId: media.imdbId,
          mediaType: media.mediaType,
          title: media.titlePt,
          season,
          episode: ep,
          releaseHint: item.title,
          lang: lang === "en" ? "en" : "pt-BR",
        }
      : null,
  });
  const isUnreleased = Boolean(meta?.isUnreleased || media.isUnreleased);
  const isBusyAny = loadingMeta || loadingTorrents;
  const seriesSeasons =
    meta && meta.seasons.length > 0 ? meta.seasons : isSeries ? [1] : [];

  const activeSelectionLabel = isSeries
    ? selectedEpisode === null
      ? t.cinemaFullSeasonShort(selectedSeason)
      : t.cinemaSeasonEpisodeShort(selectedSeason, selectedEpisode)
    : null;

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.18 }}
          onClick={onClose}
          className="fixed inset-0 z-50 flex items-center justify-end bg-black/75 backdrop-blur-sm"
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={primaryTitle}
            data-dark-surface="true"
            initial={{ x: 48, opacity: 0 }}
            animate={{ x: 0, opacity: 1 }}
            exit={{ x: 36, opacity: 0 }}
            transition={{ type: "spring", bounce: 0, duration: 0.28 }}
            onClick={(e) => e.stopPropagation()}
            className="relative flex h-full w-full max-w-5xl flex-col overflow-hidden border-l border-[#F59E0B]/25 bg-[#090B12]/97 shadow-2xl"
          >
            {/* Header */}
            <div className="flex items-center justify-between border-b border-white/[0.1] bg-[#0B0E17] px-6 py-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="truncate font-display text-sm font-bold text-[#F8F9FC]">
                    {primaryTitle}
                  </span>
                  {media.imdbId.startsWith("tt") ? (
                    <span className="rounded bg-[#F59E0B]/20 px-1.5 py-0.5 font-mono text-[10.5px] font-bold text-[#FDE68A]">
                      {media.imdbId}
                    </span>
                  ) : media.sourceSite ? (
                    <span className="rounded bg-[#10B981]/20 px-1.5 py-0.5 text-[10.5px] font-bold text-[#6EE7B7]">
                      {media.sourceSite}
                    </span>
                  ) : null}
                </div>
              </div>

              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={() =>
                    onOpenExternalUrl(
                      media.imdbId.startsWith("tt")
                        ? media.imdbUrl
                        : media.sourcePageUrl || media.imdbUrl,
                    )
                  }
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[#F59E0B]/40 bg-[#F59E0B]/15 px-2.5 text-xs font-bold text-[#FDE68A] hover:bg-[#F59E0B]/25"
                >
                  <span>
                    {media.imdbId.startsWith("tt")
                      ? t.imdbLinkLabel
                      : media.sourceSite || (lang === "en" ? "Source" : "Fonte")}
                  </span>
                  <ExternalLink className="h-3 w-3" />
                </button>

                <button
                  type="button"
                  disabled={isBusyAny}
                  onClick={onRefresh}
                  title={t.syncAgain}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-white/[0.12] hover:text-white disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 ${isBusyAny ? "animate-spin text-[#F59E0B]" : ""}`}
                  />
                </button>

                <button
                  type="button"
                  aria-label={t.close}
                  onClick={onClose}
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-[#F59E0B] hover:text-[#090B12]"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            {/* Scrollable Body */}
            <div ref={bodyRef} className="flex-1 overflow-y-auto">
              {/* HD Cinema Backdrop Banner */}
              <div className="relative overflow-hidden border-b border-white/[0.1]">
                <div className="relative h-52 w-full sm:h-64">
                  <img
                    src={
                      toCachedCoverUrl(media.backdropUrl || media.posterUrl, {
                        title: primaryTitle,
                        kind: media.mediaType === "series" ? "series" : "movie",
                      }) ||
                      media.backdropUrl ||
                      media.posterUrl
                    }
                    alt=""
                    aria-hidden="true"
                    decoding="async"
                    className="h-full w-full object-cover object-center opacity-80 saturate-[1.15]"
                  />
                  <div
                    className="absolute inset-0"
                    style={{
                      background:
                        "linear-gradient(180deg, rgba(9, 11, 18, 0.2) 0%, rgba(9, 11, 18, 0.78) 72%, rgba(9, 11, 18, 0.98) 100%)",
                    }}
                  />
                </div>

                <div className="relative z-10 -mt-24 flex flex-col gap-6 px-6 pb-6 sm:flex-row sm:px-8">
                  <div className="cinema-poster-frame h-60 w-40 shrink-0 overflow-hidden bg-[#10131F] ring-1 ring-[#F59E0B]/40 shadow-2xl">
                    <img
                      src={
                        toCachedCoverUrl(media.posterUrl, {
                          title: primaryTitle,
                          kind: media.mediaType === "series" ? "series" : "movie",
                        }) || media.posterUrl
                      }
                      alt={primaryTitle}
                      decoding="async"
                      className="h-full w-full object-cover"
                    />
                  </div>

                  <div className="min-w-0 flex-1 space-y-3 pt-2 sm:pt-8">
                    <div className="flex flex-wrap items-center gap-2 text-xs">
                      {isUnreleased && (
                        <span className="inline-flex items-center gap-1.5 rounded-md bg-[#F59E0B] px-2.5 py-1 font-display font-extrabold text-[#090B12]">
                          <CalendarClock className="h-3.5 w-3.5" />
                          {t.notReleasedBadge}
                        </span>
                      )}

                      {media.imdbRating && (
                        <span className="inline-flex items-center gap-1 rounded-md bg-[#F59E0B] px-2.5 py-1 font-mono font-extrabold text-[#090B12]">
                          <Star className="h-3.5 w-3.5 fill-[#090B12] text-[#090B12]" />
                          IMDb {media.imdbRating}
                          {media.voteCount
                            ? ` (${t.cinemaVotesLabel(media.voteCount)})`
                            : ""}
                        </span>
                      )}

                      {media.metascore && (
                        <span className="rounded-md bg-[#10B981]/20 px-2.5 py-1 font-mono font-bold text-[#6EE7B7]">
                          Metascore {media.metascore}
                        </span>
                      )}

                      {media.year && (
                        <span className="rounded-md border border-white/15 bg-[#0D101B]/90 px-2.5 py-1 font-mono text-[#E2E6F3]">
                          {media.year}
                        </span>
                      )}

                      {media.runtime && (
                        <span className="rounded-md border border-white/15 bg-[#0D101B]/85 px-2.5 py-1 text-[#D5DCF0]">
                          {media.runtime}
                        </span>
                      )}

                      {media.director && (
                        <span className="rounded-md border border-white/12 bg-[#0D101B]/75 px-2.5 py-1 text-[#C5CBE0]">
                          {lang === "en" ? "Dir:" : "Dir.:"} {media.director}
                        </span>
                      )}
                    </div>

                    <div>
                      <h2 className="line-clamp-2 font-display text-2xl font-extrabold tracking-tight text-white sm:text-3xl">
                        {primaryTitle}
                      </h2>
                      {secondaryTitle && (
                        <p className="mt-0.5 line-clamp-1 text-sm text-[#9DA6C2]">
                          {secondaryTitle}
                        </p>
                      )}
                    </div>

                    {meta?.awards && (
                      <div className="inline-flex items-center gap-1.5 rounded-lg border border-[#F59E0B]/30 bg-[#F59E0B]/10 px-3 py-1 text-xs font-medium text-[#FDE68A]">
                        <Award className="h-3.5 w-3.5 shrink-0" />
                        <span>{meta.awards}</span>
                      </div>
                    )}

                    {/* Next Episode or Movie Release Date Banner */}
                    {(() => {
                      const nextEpBanner =
                        lang === "en"
                          ? meta?.nextEpisodeLabelEn
                          : meta?.nextEpisodeLabelPt;
                      const movieRelBanner =
                        lang === "en"
                          ? meta?.releaseDateEn || media.releaseDateEn
                          : meta?.releaseDatePt || media.releaseDatePt;
                      const bannerText = nextEpBanner || movieRelBanner;
                      if (!bannerText) return null;
                      return (
                        <div className="inline-flex items-center gap-2 rounded-lg border border-[#F59E0B]/40 bg-[#F59E0B]/15 px-3 py-1.5 text-xs font-semibold text-[#FDE68A]">
                          <CalendarClock className="h-4 w-4 shrink-0 text-[#FBBF24]" />
                          <span>{bannerText}</span>
                        </div>
                      );
                    })()}

                    {/* Quality Verification Summary Banner */}
                    {torrentsSummary && !loadingTorrents && (
                      <div
                        className={`inline-flex items-center gap-2 rounded-lg border px-3 py-1.5 text-xs font-semibold ${
                          torrentsSummary.hasGoodQuality
                            ? "border-[#10B981]/45 bg-[#10B981]/15 text-[#6EE7B7]"
                            : torrentsSummary.hasOnlyCam
                              ? "border-[#F59E0B]/55 bg-[#F59E0B]/18 text-[#FDE68A]"
                              : "border-white/15 bg-white/[0.06] text-[#C5CBE0]"
                        }`}
                      >
                        {torrentsSummary.hasGoodQuality ? (
                          <ShieldCheck className="h-4 w-4 shrink-0" />
                        ) : (
                          <AlertTriangle className="h-4 w-4 shrink-0" />
                        )}
                        <span>
                          {lang === "en"
                            ? torrentsSummary.qualitySummaryEn
                            : torrentsSummary.qualitySummaryPt}
                        </span>
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-2.5 pt-1">
                      {isSeries && (
                        <>
                          <button
                            type="button"
                            disabled={seriesBatchDownloading}
                            onClick={() =>
                              void onDownloadSeriesSeason(
                                media,
                                selectedSeason,
                                airedSeasonEpisodeNumbers,
                                autoSubtitle,
                              )
                            }
                            className="cinema-btn-gold h-10 px-4 text-xs"
                          >
                            {seriesBatchDownloading ? (
                              <Loader2 className="h-4 w-4 animate-spin" />
                            ) : (
                              <FolderDown className="h-4 w-4" />
                            )}
                            <span>
                              {seriesFolderStatus &&
                              seriesFolderStatus.downloadedEpisodes.length > 0 &&
                              seriesFolderStatus.missingEpisodes.length > 0
                                ? t.cinemaSeriesCompleteBtn(
                                    seriesFolderStatus.missingEpisodes.length,
                                    selectedSeason,
                                  )
                                : t.cinemaSeriesDownloadSeasonBtn(
                                    selectedSeason,
                                  )}
                            </span>
                          </button>

                          <button
                            type="button"
                            onClick={() =>
                              void onToggleSeriesAutoSync(
                                media,
                                selectedSeason,
                                autoSubtitle,
                                !(seriesFolderStatus?.autoSyncEnabled ?? false),
                              )
                            }
                            className={
                              seriesFolderStatus?.autoSyncEnabled
                                ? "anime-btn-ivory h-10 px-3.5 text-xs"
                                : "anime-btn-ghost h-10 px-3.5 text-xs"
                            }
                          >
                            <FolderCheck className="h-4 w-4" />
                            <span>
                              {seriesFolderStatus?.autoSyncEnabled
                                ? t.autoDownloadToggleOn
                                : t.autoDownloadToggleOff}
                            </span>
                          </button>
                        </>
                      )}

                      {media.trailerUrl && (
                        <button
                          type="button"
                          onClick={() => onOpenExternalUrl(media.trailerUrl!)}
                          className="anime-btn-ghost h-10 px-4 text-xs"
                        >
                          <Play className="h-3.5 w-3.5 fill-current" />
                          <span>{t.watchTrailer}</span>
                        </button>
                      )}

                      <button
                        type="button"
                        disabled={busySub}
                        onClick={async () => {
                          setBusySub(true);
                          try {
                            await onDownloadSubtitleOnly(
                              media,
                              isSeries ? selectedSeason : null,
                              isSeries ? (selectedEpisode ?? 1) : null,
                            );
                          } finally {
                            setBusySub(false);
                          }
                        }}
                        className="anime-btn-ghost h-10 px-4 text-xs"
                      >
                        {busySub ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <Subtitles className="h-3.5 w-3.5 text-[#38BDF8]" />
                        )}
                        <span>{t.cinemaSubOnlyBtn}</span>
                      </button>
                    </div>

                    {isSeries && seriesFolderStatus && (
                      <div className="flex flex-wrap items-center gap-2.5 pt-1 text-xs">
                        <span className="inline-flex items-center gap-1.5 rounded-lg border border-white/12 bg-[#0D101B]/90 px-3 py-1.5 text-[#D5DCF0]">
                          <FolderCheck className="h-3.5 w-3.5 text-[#6EE7B7]" />
                          {t.cinemaSeriesFolderSummary(
                            seriesFolderStatus.season,
                            seriesFolderStatus.downloadedEpisodes.length,
                            seriesFolderStatus.missingEpisodes.length,
                          )}
                        </span>

                        {seriesFolderStatus.folderExists && (
                          <button
                            type="button"
                            onClick={() =>
                              onOpenLocalFolder(seriesFolderStatus.folderPath)
                            }
                            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.06] px-2.5 py-1.5 font-semibold text-[#E2E6F3] hover:bg-white/[0.12] hover:text-white"
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                            <span>{t.openFolderBtn}</span>
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              </div>

              <div className="space-y-7 p-6 sm:p-8">
                {/* Genres + IMDb Synopsis */}
                <section className="space-y-3">
                  {media.genres.length > 0 && (
                    <div className="flex flex-wrap gap-1.5">
                      {media.genres.map((g) => (
                        <span
                          key={g}
                          className="rounded-md border border-white/12 bg-white/[0.06] px-2.5 py-1 text-xs font-medium text-[#E2E6F3]"
                        >
                          {g}
                        </span>
                      ))}
                    </div>
                  )}

                  {errorMeta && !loadingMeta && (
                    <div className="rounded-xl border border-[#FF2E63]/35 bg-[#FF2E63]/10 px-4 py-2.5 text-xs text-[#FFD1DC]">
                      {errorMeta}
                    </div>
                  )}

                  {loadingMeta && !activeSynopsis ? (
                    <div className="space-y-2">
                      <div className="h-3.5 w-full animate-pulse rounded bg-white/10" />
                      <div className="h-3.5 w-4/5 animate-pulse rounded bg-white/[0.07]" />
                    </div>
                  ) : (
                    <p className="max-w-4xl text-sm leading-relaxed text-[#D5DCF0]">
                      {activeSynopsis || "..."}
                    </p>
                  )}
                </section>

                {/* Favorites, Custom Lists & Watched Progress Bar */}
                {onLibraryEntryUpdated && onToggleAutoSave && onCreateList && (() => {
                  const totalUnits = isSeries
                    ? (meta?.episodes.length ?? seasonEpisodes.length) || null
                    : 1;
                  const cinemaEntryInput: UpsertEntryInput = {
                    entryKey: `${isSeries ? "series" : "movie"}:${media.imdbId}`,
                    mediaKind: isSeries ? "series" : "movie",
                    title: primaryTitle,
                    titleAlt: secondaryTitle ?? null,
                    coverUrl: media.posterUrl,
                    year: media.year,
                    score: media.imdbRating,
                    genres: media.genres,
                    imdbId: media.imdbId,
                    totalUnits,
                  };
                  return (
                    <MediaLibraryControls
                      lang={lang}
                      entryInput={cinemaEntryInput}
                      entry={libraryEntry}
                      customLists={customLists}
                      autoSave={autoSave}
                      onToggleAutoSave={onToggleAutoSave}
                      onEntryUpdated={onLibraryEntryUpdated}
                      onEntryRemoved={onLibraryEntryRemoved}
                      onCreateList={onCreateList}
                      onMarkAllCompleted={async () => {
                        const ids = isSeries
                          ? (meta?.episodes.length
                              ? meta.episodes.map(
                                  (e) =>
                                    `S${String(e.season).padStart(2, "0")}E${String(e.episode).padStart(2, "0")}`,
                                )
                              : ["S01E01"])
                          : ["movie"];
                        const updated = await api.libraryMarkUnitsBatch({
                          input: cinemaEntryInput,
                          unitIds: ids,
                          markCompleted: true,
                          markStatusCompleted: true,
                        });
                        onLibraryEntryUpdated(updated);
                      }}
                      markAllLabel={
                        isSeries
                          ? t.markAllWatched
                          : lang === "pt-BR"
                            ? "Marcar Filme Assistido"
                            : "Mark Movie Watched"
                      }
                      unitLabelPlural={
                        isSeries
                          ? "eps"
                          : lang === "pt-BR"
                            ? "filme"
                            : "movie"
                      }
                      accent="gold"
                    />
                  );
                })()}

                {/* Movie Sequels / Franchise Relations */}
                {meta && meta.sequels.length > 0 && (
                  <section className="space-y-3">
                    <div className="flex items-center gap-2">
                      <Layers className="h-4 w-4 text-[#F59E0B]" />
                      <h3 className="font-display text-base font-bold text-white">
                        {t.cinemaSequelsTitle}
                      </h3>
                    </div>

                    <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
                      {meta.sequels.map((rel) => {
                        const relTitle =
                          lang === "en"
                            ? rel.media.titleOriginal
                            : rel.media.titlePt;
                        const relLabel =
                          lang === "en" ? rel.relationEn : rel.relationPt;
                        return (
                          <button
                            key={rel.media.imdbId}
                            type="button"
                            onClick={() => onSelectRelatedTitle(rel.media)}
                            className="yozora-panel group flex cursor-pointer items-center gap-3 rounded-xl p-2.5 text-left transition-colors hover:border-[#F59E0B]/55 hover:bg-white/[0.05]"
                          >
                            <div className="h-16 w-11 shrink-0 overflow-hidden rounded-lg bg-[#10131F] ring-1 ring-white/12">
                              {rel.media.posterUrl ? (
                                <img
                                  src={rel.media.posterUrl}
                                  alt={relTitle}
                                  loading="lazy"
                                  decoding="async"
                                  className="h-full w-full object-cover transition-transform duration-200 group-hover:scale-105"
                                />
                              ) : (
                                <div className="flex h-full w-full items-center justify-center text-[#858EA8]">
                                  {rel.media.mediaType === "series" ? (
                                    <Tv className="h-4 w-4" />
                                  ) : (
                                    <Film className="h-4 w-4" />
                                  )}
                                </div>
                              )}
                            </div>

                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="flex flex-wrap items-center gap-1">
                                <span className="inline-block rounded bg-[#F59E0B]/18 px-1.5 py-0.5 text-[10px] font-bold uppercase tracking-wide text-[#FDE68A]">
                                  {relLabel}
                                </span>
                                {rel.media.isUnreleased && (
                                  <span className="inline-flex items-center gap-0.5 rounded bg-[#F59E0B] px-1.5 py-0.5 text-[9.5px] font-extrabold text-[#090B12]">
                                    <CalendarClock className="h-2.5 w-2.5" />
                                    {t.notReleasedShort}
                                  </span>
                                )}
                              </div>
                              <div className="line-clamp-1 font-display text-xs font-bold text-white group-hover:text-[#FBBF24]">
                                {relTitle}
                              </div>
                              <div className="flex items-center gap-2 font-mono text-[10.5px] text-[#9DA6C2]">
                                {rel.media.year && <span>{rel.media.year}</span>}
                                {rel.media.imdbRating && (
                                  <span className="inline-flex items-center gap-0.5 text-[#FDE68A]">
                                    <Star className="h-2.5 w-2.5 fill-[#F59E0B] text-[#F59E0B]" />
                                    {rel.media.imdbRating}
                                  </span>
                                )}
                              </div>
                              {(lang === "en"
                                ? rel.media.releaseDateEn
                                : rel.media.releaseDatePt) && (
                                <div className="truncate text-[10.5px] font-medium text-[#FDE68A]">
                                  {lang === "en"
                                    ? rel.media.releaseDateEn
                                    : rel.media.releaseDatePt}
                                </div>
                              )}
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </section>
                )}

                {/* TV Series Season & Episode Picker */}
                {isSeries && seriesSeasons.length > 0 && (
                  <section className="yozora-panel space-y-3 rounded-xl p-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <h3 className="font-display text-sm font-bold text-white">
                        {t.cinemaEpisodesTitle}
                      </h3>
                      <div className="flex flex-wrap gap-1.5">
                        {seriesSeasons.map((s) => (
                          <button
                            key={s}
                            type="button"
                            onClick={() => onSelectSeasonEpisode(s, null)}
                            className={`cursor-pointer rounded-lg px-3 py-1.5 font-display text-xs font-bold transition-colors ${
                              selectedSeason === s
                                ? "bg-[#F59E0B] text-[#090B12]"
                                : "bg-white/[0.07] text-[#C5CBE0] hover:bg-white/[0.14] hover:text-white"
                            }`}
                          >
                            {t.cinemaSeasonTab(s)}
                          </button>
                        ))}
                      </div>
                    </div>

                    {/* Season & Overall Series Watched Progress Banner */}
                    {onLibraryEntryUpdated && (() => {
                      const watchedSet = new Set(libraryEntry?.completedUnits ?? []);
                      const seasonKeys = seasonEpisodes.map(
                        (e) =>
                          `S${String(e.season).padStart(2, "0")}E${String(e.episode).padStart(2, "0")}`,
                      );
                      const watchedInSeason = seasonKeys.filter((k) =>
                        watchedSet.has(k),
                      ).length;
                      const remInSeason = Math.max(
                        seasonKeys.length - watchedInSeason,
                        0,
                      );
                      const totalSeriesEps = meta?.episodes.length ?? seasonKeys.length;
                      const totalRemSeries = Math.max(
                        totalSeriesEps - watchedSet.size,
                        0,
                      );
                      return (
                        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[#10B981]/25 bg-[#10B981]/[0.07] px-3 py-2 text-xs">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="font-bold text-[#6EE7B7]">
                              {lang === "pt-BR"
                                ? `${selectedSeason}ª Temp.: ${watchedInSeason}/${seasonKeys.length} assistidos`
                                : `Season ${selectedSeason}: ${watchedInSeason}/${seasonKeys.length} watched`}
                            </span>
                            <span
                              className={`rounded px-2 py-0.5 font-mono text-[11px] font-bold ${
                                remInSeason === 0 && seasonKeys.length > 0
                                  ? "bg-[#10B981]/25 text-[#6EE7B7]"
                                  : "bg-[#F59E0B]/20 text-[#FDE68A]"
                              }`}
                            >
                              {remInSeason === 0 && seasonKeys.length > 0
                                ? lang === "pt-BR"
                                  ? "Temporada concluída!"
                                  : "Season completed!"
                                : lang === "pt-BR"
                                  ? `Faltam ${remInSeason} EP na temp.`
                                  : `${remInSeason} EP left in season`}
                            </span>
                            {totalSeriesEps > seasonKeys.length && (
                              <span className="text-[11px] text-[#9DA6C2]">
                                ({lang === "pt-BR"
                                  ? `Total série: ${watchedSet.size}/${totalSeriesEps} · Faltam ${totalRemSeries}`
                                  : `Whole series: ${watchedSet.size}/${totalSeriesEps} · ${totalRemSeries} left`})
                              </span>
                            )}
                          </div>

                          {seasonKeys.length > 0 && remInSeason > 0 && (
                            <button
                              type="button"
                              onClick={async () => {
                                const cinemaEntryInput: UpsertEntryInput = {
                                  entryKey: `series:${media.imdbId}`,
                                  mediaKind: "series",
                                  title: primaryTitle,
                                  titleAlt: secondaryTitle ?? null,
                                  coverUrl: media.posterUrl,
                                  year: media.year,
                                  score: media.imdbRating,
                                  genres: media.genres,
                                  imdbId: media.imdbId,
                                  totalUnits: totalSeriesEps || null,
                                };
                                const updated = await api.libraryMarkUnitsBatch({
                                  input: cinemaEntryInput,
                                  unitIds: seasonKeys,
                                  markCompleted: true,
                                  markStatusCompleted: false,
                                });
                                onLibraryEntryUpdated(updated);
                              }}
                              className="cursor-pointer rounded-md bg-[#10B981] px-2.5 py-1 text-[11px] font-bold text-[#06120E] hover:brightness-110"
                            >
                              {lang === "pt-BR"
                                ? `Marcar ${selectedSeason}ª Temp. Assistida`
                                : `Mark Season ${selectedSeason} Watched`}
                            </button>
                          )}
                        </div>
                      );
                    })()}

                    <div className="flex max-h-44 flex-wrap gap-1.5 overflow-y-auto pt-1">
                      <button
                        type="button"
                        onClick={() =>
                          onSelectSeasonEpisode(selectedSeason, null)
                        }
                        className={`cursor-pointer rounded-lg border px-3 py-1.5 text-left text-xs font-semibold transition-colors ${
                          selectedEpisode === null
                            ? "border-[#F59E0B] bg-[#F59E0B]/20 text-[#FDE68A]"
                            : "border-white/12 bg-white/[0.05] text-[#E2E6F3] hover:border-white/25"
                        }`}
                      >
                        {t.cinemaFullSeasonBtn}
                      </button>

                      {seasonEpisodes.map((ep) => {
                        const active =
                          ep.season === selectedSeason &&
                          ep.episode === selectedEpisode;
                        const epKey = `S${String(ep.season).padStart(2, "0")}E${String(ep.episode).padStart(2, "0")}`;
                        const epWatched = Boolean(
                          libraryEntry?.completedUnits.includes(epKey),
                        );
                        return (
                          <div
                            key={`${ep.season}-${ep.episode}`}
                            className={`inline-flex items-center overflow-hidden rounded-lg border transition-colors ${
                              active
                                ? "border-[#F59E0B] bg-[#F59E0B]/20 text-[#FDE68A]"
                                : epWatched
                                  ? "border-[#10B981]/40 bg-[#10B981]/12 text-[#6EE7B7]"
                                  : "border-white/10 bg-white/[0.04] text-[#D5DCF0] hover:border-white/25"
                            }`}
                          >
                            {onLibraryEntryUpdated && (
                              <button
                                type="button"
                                title={
                                  epWatched
                                    ? lang === "pt-BR"
                                      ? "Desmarcar assistido"
                                      : "Unmark watched"
                                    : lang === "pt-BR"
                                      ? "Marcar episódio assistido"
                                      : "Mark episode watched"
                                }
                                onClick={async (ev) => {
                                  ev.stopPropagation();
                                  const cinemaEntryInput: UpsertEntryInput = {
                                    entryKey: `series:${media.imdbId}`,
                                    mediaKind: "series",
                                    title: primaryTitle,
                                    titleAlt: secondaryTitle ?? null,
                                    coverUrl: media.posterUrl,
                                    year: media.year,
                                    score: media.imdbRating,
                                    genres: media.genres,
                                    imdbId: media.imdbId,
                                    totalUnits:
                                      (meta?.episodes.length ??
                                        seasonEpisodes.length) ||
                                      null,
                                  };
                                  const updated = await api.libraryToggleUnit({
                                    input: cinemaEntryInput,
                                    unitId: epKey,
                                    unitNumber: ep.episode,
                                    unitLabel: `${epKey} · ${ep.title}`,
                                    completed: !epWatched,
                                  });
                                  onLibraryEntryUpdated(updated);
                                }}
                                className={`flex h-full cursor-pointer items-center justify-center border-r border-white/10 px-1.5 py-1.5 ${
                                  epWatched
                                    ? "bg-[#10B981] text-[#06120E]"
                                    : "text-[#858EA8] hover:text-white"
                                }`}
                              >
                                <Check className="h-3 w-3" strokeWidth={3} />
                              </button>
                            )}
                            <button
                              type="button"
                              title={ep.title}
                              onClick={() =>
                                onSelectSeasonEpisode(ep.season, ep.episode)
                              }
                              className="cursor-pointer px-2.5 py-1.5 text-left text-xs font-semibold"
                            >
                              <span className="font-mono">
                                Ep {String(ep.episode).padStart(2, "0")}
                              </span>
                              <span className="ml-1.5 hidden max-w-[130px] truncate sm:inline">
                                {ep.title}
                              </span>
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                )}

                {/* Unreleased Notice Banner */}
                {isUnreleased && (
                  <div className="flex items-start gap-3 rounded-xl border border-[#F59E0B]/50 bg-[#F59E0B]/14 p-4 text-xs text-[#FEF3C7]">
                    <CalendarClock className="mt-0.5 h-5 w-5 shrink-0 text-[#FBBF24]" />
                    <div className="space-y-1">
                      <div className="font-display text-sm font-bold text-[#FDE68A]">
                        {t.notReleasedBadge}
                        {(lang === "en"
                          ? meta?.releaseDateEn || media.releaseDateEn
                          : meta?.releaseDatePt || media.releaseDatePt)
                          ? ` · ${
                              lang === "en"
                                ? meta?.releaseDateEn || media.releaseDateEn
                                : meta?.releaseDatePt || media.releaseDatePt
                            }`
                          : ""}
                      </div>
                      <p className="leading-relaxed text-[#FDE68A]/90">
                        {t.notReleasedCinemaDesc(isSeries)}
                      </p>
                    </div>
                  </div>
                )}

                {/* Multi-Source Verified Torrents */}
                <section className="space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                      <h3 className="font-display text-lg font-bold text-white">
                        {t.availableDownloads}
                        {activeSelectionLabel ? ` · ${activeSelectionLabel}` : ""}
                      </h3>
                      <p className="text-xs text-[#9DA6C2]">
                        {t.cinemaSourcesLine}
                      </p>
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                      {(
                        [
                          { id: "all", label: t.cinemaFilterAll },
                          { id: "pt", label: t.cinemaFilterPtAudio },
                          { id: "subbed", label: t.cinemaFilterSubbed },
                        ] as const
                      ).map((tab) => (
                        <button
                          key={tab.id}
                          type="button"
                          onClick={() => setAudioFilter(tab.id)}
                          className={`cursor-pointer rounded-lg px-3 py-1.5 text-xs font-semibold transition-colors ${
                            audioFilter === tab.id
                              ? "bg-[#F59E0B] text-[#090B12]"
                              : "bg-white/[0.07] text-[#C5CBE0] hover:bg-white/[0.14] hover:text-white"
                          }`}
                        >
                          {tab.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  {/* Quality & Automatic PT-BR Subtitle Toggles */}
                  <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-white/10 bg-[#0D101B]/80 px-4 py-2.5 text-xs">
                    <label className="flex cursor-pointer items-center gap-2 text-[#E2E6F3]">
                      <input
                        type="checkbox"
                        checked={autoSubtitle}
                        onChange={(e) => setAutoSubtitle(e.target.checked)}
                        className="h-4 w-4 accent-[#F59E0B]"
                      />
                      <Subtitles className="h-4 w-4 text-[#38BDF8]" />
                      <span>{t.cinemaAutoSubLabel}</span>
                    </label>

                    <button
                      type="button"
                      onClick={() => setHideCam((v) => !v)}
                      className={`cursor-pointer rounded-lg border px-3 py-1 font-semibold transition-colors ${
                        hideCam
                          ? "border-[#10B981]/50 bg-[#10B981]/15 text-[#6EE7B7]"
                          : "border-white/15 bg-white/[0.05] text-[#C5CBE0]"
                      }`}
                    >
                      {t.cinemaHideCam}
                    </button>

                    {onChooseCinemaFolder && (
                      <button
                        type="button"
                        onClick={onChooseCinemaFolder}
                        title={cinemaDownloadDir || ""}
                        className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#F59E0B]/40 bg-[#F59E0B]/12 px-3 py-1 font-semibold text-[#FDE68A] hover:bg-[#F59E0B]/22"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                        <span className="max-w-[180px] truncate">
                          {lang === "pt-BR"
                            ? "Pasta Filmes/Séries"
                            : "Movies/TV Folder"}
                          {cinemaDownloadDir
                            ? ` · ${cinemaDownloadDir.split(/[\\/]/).pop()}`
                            : ""}
                        </span>
                      </button>
                    )}
                  </div>

                  {loadingTorrents && (
                    <div className="yozora-panel flex items-center gap-3 rounded-xl p-5 text-sm text-[#D5DCF0]">
                      <Loader2 className="h-5 w-5 animate-spin text-[#F59E0B]" />
                      <span>{t.cinemaSearchingTorrents}</span>
                    </div>
                  )}

                  {errorTorrents && !loadingTorrents && (
                    <div className="rounded-xl border border-[#FF2E63]/40 bg-[#FF2E63]/12 p-4 text-xs text-[#FFD1DC]">
                      {errorTorrents}
                    </div>
                  )}

                  {!loadingTorrents &&
                    filteredTorrents.length === 0 &&
                    !errorTorrents && (
                      <div className="yozora-panel rounded-xl p-6 text-center text-sm text-[#9DA6C2]">
                        {lang === "en"
                          ? "No torrents matched the current filter."
                          : "Nenhum torrent corresponde ao filtro atual."}
                      </div>
                    )}

                  {!loadingTorrents && filteredTorrents.length > 0 && (
                    <div className="space-y-2.5">
                      {filteredTorrents.map((item) => {
                        const isBusy = busyId === item.id;
                        const willGrabSub =
                          autoSubtitle && item.needsExternalSubtitle;
                        const seasonBadge =
                          (lang === "en"
                            ? item.seasonBadgeEn
                            : item.seasonBadgePt) ||
                          (isSeries ? activeSelectionLabel : null);
                        const dlSeason = isSeries
                          ? (item.detectedSeason ?? selectedSeason)
                          : null;
                        const dlEpisode = isSeries
                          ? item.isSeasonPack
                            ? null
                            : (item.detectedEpisode ?? selectedEpisode)
                          : null;

                        return (
                          <div
                            key={item.id}
                            className={`yozora-panel flex flex-col justify-between gap-3 rounded-xl px-4 py-3 sm:flex-row sm:items-center ${
                              item.isCamOrLowQuality
                                ? "border-[#F59E0B]/40"
                                : "border-white/[0.1]"
                            }`}
                          >
                            <div className="min-w-0 flex-1 space-y-1.5">
                              <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                                {/* Season / Episode Badge */}
                                {seasonBadge && (
                                  <span
                                    className={`inline-flex items-center gap-1 rounded px-2 py-0.5 font-display font-bold ${
                                      item.isSeasonPack
                                        ? "bg-[#A855F7]/25 text-[#E9D5FF]"
                                        : "bg-[#6366F1]/25 text-[#C7D2FE]"
                                    }`}
                                  >
                                    <Tv className="h-3 w-3" />
                                    {seasonBadge}
                                  </span>
                                )}

                                {/* Quality Verification Badge */}
                                <span
                                  className={`inline-flex items-center gap-1 rounded px-2 py-0.5 font-bold ${
                                    item.isCamOrLowQuality
                                      ? "bg-[#EF4444]/25 text-[#FCA5A5]"
                                      : item.qualityTier === "excellent"
                                        ? "bg-[#F59E0B]/22 text-[#FDE68A]"
                                        : "bg-[#10B981]/20 text-[#6EE7B7]"
                                  }`}
                                >
                                  {item.isCamOrLowQuality ? (
                                    <AlertTriangle className="h-3 w-3" />
                                  ) : (
                                    <CheckCircle2 className="h-3 w-3" />
                                  )}
                                  {lang === "en"
                                    ? item.qualityBadgeEn
                                    : item.qualityBadgePt}
                                </span>

                                {/* Audio / Subtitle Badge */}
                                <span
                                  className={`inline-flex items-center gap-1 rounded px-2 py-0.5 font-semibold ${
                                    item.isDubbedOrDual
                                      ? "bg-[#10B981]/20 text-[#6EE7B7]"
                                      : "bg-[#38BDF8]/18 text-[#7DD3FC]"
                                  }`}
                                >
                                  {item.needsExternalSubtitle && (
                                    <Subtitles className="h-3 w-3" />
                                  )}
                                  {lang === "en"
                                    ? item.audioLabelEn
                                    : item.audioLabelPt}
                                </span>

                                {/* Source & Stats */}
                                <span className="rounded bg-white/10 px-1.5 py-0.5 font-mono text-[#E2E6F3]">
                                  {item.source}
                                </span>
                                <span className="font-mono text-[#C5CBE0]">
                                  {item.sizeLabel}
                                </span>
                                <span className="inline-flex items-center gap-1 font-mono font-semibold text-[#6EE7B7]">
                                  <Users className="h-3 w-3" />
                                  {item.seeders}
                                </span>
                              </div>

                              <div className="truncate text-xs font-medium text-[#F8F9FC]">
                                {item.title}
                              </div>
                            </div>

                            {onWatch && item.magnetUri && (
                              <button
                                type="button"
                                onClick={() => {
                                  const ep = isSeries ? (dlEpisode ?? item.detectedEpisode ?? null) : null;
                                  const season = isSeries ? (dlSeason ?? item.detectedSeason ?? null) : null;
                                  // Série sem número de episódio = pacote da temporada: escolher na lista.
                                  if (isSeries && ep == null) {
                                    setPackPick({ item, season, willGrabSub });
                                    return;
                                  }
                                  onWatch(cinemaLaunch(item, season, ep, null, willGrabSub));
                                }}
                                className="cinema-btn-gold h-9 shrink-0 px-3.5 text-xs"
                              >
                                <PlayCircle className="h-3.5 w-3.5" />
                                <span>{lang === "en" ? "Watch" : "Assistir"}</span>
                              </button>
                            )}
                            <button
                              type="button"
                              disabled={isBusy}
                              onClick={async () => {
                                setBusyId(item.id);
                                try {
                                  await onDownloadTorrent(
                                    item,
                                    media,
                                    willGrabSub,
                                    dlSeason,
                                    dlEpisode,
                                  );
                                } finally {
                                  setBusyId(null);
                                }
                              }}
                              className="cinema-btn-gold h-9 shrink-0 px-3.5 text-xs"
                            >
                              {isBusy ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <ArrowDownToLine className="h-3.5 w-3.5" />
                              )}
                              <span>
                                {willGrabSub
                                  ? lang === "en"
                                    ? "Download + .srt"
                                    : "Baixar + Legenda"
                                  : t.downloadInApp}
                              </span>
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </section>

                {/* Cast */}
                {meta && meta.cast.length > 0 && (
                  <section className="space-y-3">
                    <h3 className="font-display text-base font-bold text-white">
                      {t.cinemaCastTitle}
                    </h3>
                    <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                      {meta.cast.map((actor) => (
                        <div
                          key={actor.id}
                          className="yozora-panel flex items-center gap-2.5 rounded-xl p-2"
                        >
                          {actor.imageUrl ? (
                            <img
                              src={actor.imageUrl}
                              alt={actor.name}
                              loading="lazy"
                              decoding="async"
                              className="h-12 w-12 shrink-0 rounded-lg object-cover"
                            />
                          ) : (
                            <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-lg bg-white/[0.08] font-display text-sm font-bold text-[#FDE68A]">
                              {actor.name.slice(0, 1)}
                            </div>
                          )}
                          <div className="min-w-0">
                            <div className="truncate text-xs font-semibold text-white">
                              {actor.name}
                            </div>
                            <div className="truncate text-[10.5px] text-[#9DA6C2]">
                              {actor.role}
                            </div>
                          </div>
                        </div>
                      ))}
                    </div>
                  </section>
                )}

                {/* Real IMDb User Reviews & Comments */}
                {meta && meta.reviews.length > 0 && (
                  <section className="space-y-3">
                    <div className="flex items-center gap-2">
                      <MessageSquareQuote className="h-4 w-4 text-[#F59E0B]" />
                      <h3 className="font-display text-base font-bold text-white">
                        {t.cinemaReviewsTitle}
                      </h3>
                    </div>
                    <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
                      {meta.reviews.map((rev, i) => (
                        <article
                          key={`${rev.author}-${i}`}
                          className="yozora-panel space-y-2 rounded-xl p-4"
                        >
                          <div className="flex items-center justify-between gap-2 text-xs">
                            <span className="truncate font-semibold text-white">
                              {rev.author}
                            </span>
                            <div className="flex items-center gap-2">
                              {rev.rating && (
                                <span className="inline-flex items-center gap-1 rounded bg-[#F59E0B]/20 px-1.5 py-0.5 font-mono text-[11px] font-bold text-[#FDE68A]">
                                  <Star className="h-3 w-3 fill-[#F59E0B] text-[#F59E0B]" />
                                  {rev.rating}/10
                                </span>
                              )}
                              {rev.date && (
                                <span className="font-mono text-[10.5px] text-[#858EA8]">
                                  {rev.date}
                                </span>
                              )}
                            </div>
                          </div>
                          {rev.summary && (
                            <h4 className="font-display text-sm font-bold text-[#FDE68A]">
                              {rev.summary}
                            </h4>
                          )}
                          <p className="text-xs leading-relaxed text-[#C5CBE0]">
                            {rev.text}
                          </p>
                        </article>
                      ))}
                    </div>
                  </section>
                )}
              </div>
            </div>
          </motion.div>
        </motion.div>
      )}
      {open && packPick && packPick.item.magnetUri && (
        <PackPicker
          key="pack-picker"
          lang={lang}
          title={media.titlePt}
          load={() => api.streamPackList(packPick.item.magnetUri ?? "")}
          sameTorrent={(src) => src.kind === "magnet" && src.magnet === packPick.item.magnetUri}
          onPick={(ep, list) => {
            const { item, season, willGrabSub } = packPick;
            setPackPick(null);
            const launch = cinemaLaunch(item, ep.season ?? season, ep.extra ? null : ep.episode, ep.fileId, willGrabSub);
            onWatch?.({ ...launch, subtitle: packEpisodeLabel(ep, lang !== "en", isMultiSeason(list)) });
          }}
          onClose={() => setPackPick(null)}
        />
      )}
    </AnimatePresence>
  );
}
