import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import type {
  AiringDayGroup,
  AppLanguage,
  AutoSyncRule,
  AutoSyncRunSummary,
  BackupRestoreResult,
  BatchCbzChapterReq,
  BatchEnqueueResult,
  BypassResult,
  CatalogFeedKind,
  CatalogMediaItem,
  CbzDownloadJob,
  CbzDownloadResult,
  CinemaCatalogResponse,
  CinemaDownloadResult,
  CinemaFeedKind,
  CinemaHubDetail,
  CinemaMetaDetail,
  CinemaScheduleResponse,
  CinemaTorrentsSummary,
  CloudAccountConfig,
  CloudProviderCatalogItem,
  CloudQuotaStatus,
  CloudSyncResult,
  CoverCacheStats,
  CoverRepairReport,
  CustomList,
  DetectedLocalCloudFolder,
  DownloadedSubtitleResult,
  LibraryEntry,
  LibraryPageResponse,
  LibrarySettings,
  LibraryStateSnapshot,
  LocalLibraryFolderItem,
  MangaCatalogResponse,
  MangaChapterPagesResponse,
  MangaFeedKind,
  MangaHubDetail,
  MangaPageTranslationResult,
  MangaSchedulePageResponse,
  MangaScheduleUpdateItem,
  MediaDownloadDirs,
  MihonImportReport,
  MobileSyncStatus,
  OcrEngineStatus,
  OfflineCbzChapter,
  OfflineMangaFolder,
  P2pDownloadItem,
  P2pDownloadCompletedEvent,
  AnimeHubSourcesEvent,
  P2pSessionSnapshot,
  SeasonalAnime,
  SeriesAutoSyncRule,
  SeriesAutoSyncSummary,
  SeriesBatchResult,
  SeriesFolderStatus,
  ShortlinkProgressEvent,
  ShortlinkResolvedEvent,
  UnifiedAnimeHub,
  UnifiedCatalogResponse,
  UpsertEntryInput,
  WallpaperItem,
} from "../types/anime";
import type {
  AppSettings,
  FeedbackDraft,
  HoleRect,
  HostInput,
  KeepTarget,
  PlayerAvailability,
  PlayerOpened,
  PlayerOpenRequest,
  PlayerStateSnapshot,
  SkipInterval,
  StreamProgress,
  UpdateInfo,
  UpdateProgress,
  WatchCategory,
  WatchProgress,
  PackListing,
} from "../types/player";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Routes any remote cover URL through Yozora's native local disk cache (`yozora://` protocol ->
 * `http://yozora.localhost/cover?...` on Windows WebView2) so covers load in <1ms offline/online
 * and self-heal automatically if an old scanlator domain dies!
 */
export function toCachedCoverUrl(
  rawUrl: string | null | undefined,
  opts?: { title?: string; kind?: string; key?: string },
): string {
  const clean = (rawUrl ?? "").trim();
  if (
    !isTauriRuntime() ||
    clean.startsWith("data:") ||
    clean.startsWith("blob:") ||
    clean.startsWith("http://yozora.localhost/")
  ) {
    return clean;
  }
  if (!clean && !opts?.title) {
    return "";
  }
  const params = new URLSearchParams();
  if (clean) params.set("u", clean);
  if (opts?.title) params.set("title", opts.title);
  if (opts?.kind) params.set("kind", opts.kind);
  if (opts?.key) params.set("key", opts.key);
  return `http://yozora.localhost/cover?${params.toString()}`;
}

/**
 * Streams a local image or audio file chosen by the user (custom wallpapers or download notification sound)
 * directly through Yozora's native `yozora://` protocol with zero base64 memory overhead.
 */
export function toLocalFileUrl(filePath: string | null | undefined): string {
  const clean = (filePath ?? "").trim();
  if (!clean) return "";
  if (
    clean.startsWith("http://") ||
    clean.startsWith("https://") ||
    clean.startsWith("data:") ||
    clean.startsWith("blob:")
  ) {
    return clean;
  }
  if (!isTauriRuntime()) return clean;
  const params = new URLSearchParams();
  params.set("p", clean);
  return `http://yozora.localhost/localfile?${params.toString()}`;
}

export function canonicalShortlinkKey(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  try {
    const parsed = new URL(trimmed);
    const host = parsed.hostname.toLowerCase();
    const path = parsed.pathname.toLowerCase();
    if (host.includes("otakufilmes.") || path.includes("/encurtar/redirect.php")) {
      const id = parsed.searchParams.get("id")?.trim();
      if (id) {
        return `otakufilmes:id:${id.toLowerCase()}`;
      }
      const urlParam =
        parsed.searchParams.get("url")?.trim() ??
        parsed.searchParams.get("magnet")?.trim();
      if (urlParam) {
        return `otakufilmes:url:${urlParam}`;
      }
    }
  } catch {
    // Keep raw trimmed fallback
  }
  return trimmed;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    units.length - 1,
  );
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 ? val.toFixed(0) : val >= 10 ? val.toFixed(1) : val.toFixed(2)} ${units[idx]}`;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 KB/s";
  return `${formatBytes(bps)}/s`;
}

export async function pickFolderDialog(
  title = "Escolher pasta onde salvar o anime",
  defaultPath?: string,
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title,
    defaultPath,
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickFileDialog(
  title: string,
  filters?: Array<{ name: string; extensions: string[] }>,
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title,
    filters,
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickMultipleFilesDialog(
  title: string,
  filters?: Array<{ name: string; extensions: string[] }>,
): Promise<string[]> {
  if (!isTauriRuntime()) return [];
  const selected = await openDialog({
    directory: false,
    multiple: true,
    title,
    filters,
  });
  if (Array.isArray(selected)) {
    return selected.filter((s): s is string => typeof s === "string");
  }
  return typeof selected === "string" ? [selected] : [];
}

export async function saveFileDialog(
  title: string,
  defaultPath?: string,
  filters?: Array<{ name: string; extensions: string[] }>,
): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  const selected = await saveDialog({
    title,
    defaultPath,
    filters,
  });
  return typeof selected === "string" ? selected : null;
}

const GENRE_PT: Record<string, string> = {
  Action: "Ação",
  Adventure: "Aventura",
  Comedy: "Comédia",
  Drama: "Drama",
  Ecchi: "Ecchi",
  Fantasy: "Fantasia",
  Horror: "Terror",
  "Mahou Shoujo": "Garotas Mágicas",
  Mecha: "Mecha",
  Music: "Música",
  Mystery: "Mistério",
  Psychological: "Psicológico",
  Romance: "Romance",
  "Sci-Fi": "Ficção Científica",
  "Slice of Life": "Cotidiano",
  Sports: "Esportes",
  Supernatural: "Sobrenatural",
  Thriller: "Suspense",
};

function statusToPt(raw?: string | null): string {
  switch (raw) {
    case "FINISHED":
      return "Completo";
    case "RELEASING":
      return "Em lançamento";
    case "NOT_YET_RELEASED":
      return "Em breve";
    case "HIATUS":
      return "Hiato";
    default:
      return "Catálogo";
  }
}

function seasonToPt(raw?: string | null): string {
  switch (raw) {
    case "WINTER":
      return "Inverno";
    case "SPRING":
      return "Primavera";
    case "SUMMER":
      return "Verão";
    case "FALL":
      return "Outono";
    default:
      return "Temporada";
  }
}

function formatToPt(raw?: string | null): string {
  switch (raw) {
    case "TV":
      return "Série TV";
    case "MOVIE":
      return "Filme";
    case "OVA":
      return "OVA";
    case "ONA":
      return "ONA";
    case "SPECIAL":
      return "Especial";
    default:
      return raw || "Série TV";
  }
}

function stripTags(raw?: string | null): string {
  if (!raw) return "";
  return raw
    .replace(/<[^>]*>/g, " ")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\(Source:[^)]+\)/gi, "")
    .replace(/\s+/g, " ")
    .trim();
}

async function browserTranslateToPt(text: string): Promise<string> {
  if (!text.trim()) return text;
  try {
    const url =
      "https://translate.googleapis.com/translate_a/single?client=gtx&sl=en&tl=pt&dt=t&dj=1&q=" +
      encodeURIComponent(text);
    const r = await fetch(url);
    const data = await r.json();
    const out = (data?.sentences || [])
      .map((s: { trans?: string }) => s.trans || "")
      .join("")
      .trim();
    return out || text;
  } catch {
    return text;
  }
}

interface RawAniMedia {
  id: number;
  idMal?: number | null;
  status?: string | null;
  format?: string | null;
  season?: string | null;
  seasonYear?: number | null;
  episodes?: number | null;
  averageScore?: number | null;
  popularity?: number | null;
  bannerImage?: string | null;
  description?: string | null;
  genres?: string[];
  title?: {
    romaji?: string | null;
    english?: string | null;
    native?: string | null;
  };
  coverImage?: {
    extraLarge?: string | null;
    large?: string | null;
  };
  nextAiringEpisode?: {
    airingAt: number;
    episode: number;
  } | null;
  studios?: {
    nodes?: Array<{ name: string }>;
  };
  trailer?: {
    id?: string | null;
    site?: string | null;
  } | null;
}

function mapBrowserAniMedia(m: RawAniMedia): CatalogMediaItem | null {
  const romaji = m.title?.romaji || m.title?.english || m.title?.native;
  const coverUrl = m.coverImage?.extraLarge || m.coverImage?.large || "";
  if (!romaji || !coverUrl) return null;

  let weekdayPt: string | null = null;
  let airingTimeBrt: string | null = null;
  if (m.nextAiringEpisode?.airingAt) {
    const d = new Date(m.nextAiringEpisode.airingAt * 1000);
    const days = [
      "Domingo",
      "Segunda-feira",
      "Terça-feira",
      "Quarta-feira",
      "Quinta-feira",
      "Sexta-feira",
      "Sábado",
    ];
    const brt = new Date(d.getTime() - 3 * 3600 * 1000);
    weekdayPt = days[brt.getUTCDay()];
    airingTimeBrt = `${String(brt.getUTCHours()).padStart(2, "0")}:${String(
      brt.getUTCMinutes(),
    ).padStart(2, "0")} BRT`;
  }

  return {
    anilistId: m.id,
    malId: m.idMal ?? null,
    malUrl: m.idMal ? `https://myanimelist.net/anime/${m.idMal}` : null,
    titleRomaji: romaji,
    titleEnglish: m.title?.english ?? null,
    titleNative: m.title?.native ?? null,
    displayTitle: romaji,
    coverUrl,
    bannerUrl: m.bannerImage || null,
    synopsis: stripTags(m.description) || null,
    score: m.averageScore ? (m.averageScore / 10).toFixed(1) : null,
    popularity: m.popularity ?? null,
    statusPt: statusToPt(m.status),
    rawStatus: m.status || "UNKNOWN",
    formatPt: formatToPt(m.format),
    seasonLabelPt:
      m.season && m.seasonYear
        ? `${seasonToPt(m.season)} ${m.seasonYear}`
        : m.seasonYear
          ? String(m.seasonYear)
          : null,
    season: m.season ?? null,
    seasonYear: m.seasonYear ?? null,
    totalEpisodes: m.episodes ?? null,
    nextEpisode: m.nextAiringEpisode?.episode ?? null,
    nextAiringAt: m.nextAiringEpisode?.airingAt ?? null,
    weekdayPt,
    airingTimeBrt,
    studio: m.studios?.nodes?.[0]?.name ?? null,
    genresPt: (m.genres || []).map((g) => GENRE_PT[g] || g),
    trailerUrl:
      m.trailer?.site?.toLowerCase() === "youtube" && m.trailer.id
        ? `https://www.youtube.com/watch?v=${m.trailer.id}`
        : null,
  };
}

async function browserFallbackCatalog(params: {
  feed: CatalogFeedKind;
  search?: string;
  genre?: string;
  customSeason?: string;
  customYear?: number;
  page?: number;
  lang?: AppLanguage;
}): Promise<UnifiedCatalogResponse> {
  const isEn = params.lang === "en";
  const query = `
    query ($page: Int, $search: String, $genre: String, $season: MediaSeason, $seasonYear: Int, $sort: [MediaSort]) {
      Page(page: $page, perPage: 30) {
        pageInfo { hasNextPage }
        media(type: ANIME, isAdult: false, search: $search, genre: $genre, season: $season, seasonYear: $seasonYear, sort: $sort) {
          id idMal status format season seasonYear episodes averageScore popularity bannerImage
          description(asHtml: false) genres
          title { romaji english native }
          coverImage { extraLarge large }
          nextAiringEpisode { airingAt episode }
          studios(isMain: true) { nodes { name } }
          trailer { id site }
        }
      }
    }
  `;
  const now = new Date();
  const curYear = now.getFullYear();
  const m = now.getMonth() + 1;
  const curSeason =
    m <= 3 ? "WINTER" : m <= 6 ? "SPRING" : m <= 9 ? "SUMMER" : "FALL";

  const variables: Record<string, unknown> = { page: params.page ?? 1 };
  if (params.search && params.search.trim().length >= 2) {
    variables.search = params.search.trim();
    variables.sort = ["SEARCH_MATCH", "POPULARITY_DESC"];
  } else if (params.feed === "season_current") {
    variables.season = curSeason;
    variables.seasonYear = curYear;
    variables.sort = ["POPULARITY_DESC", "SCORE_DESC"];
  } else if (params.feed === "top_rated") {
    variables.sort = ["SCORE_DESC", "POPULARITY_DESC"];
  } else if (params.feed === "popular") {
    variables.sort = ["POPULARITY_DESC"];
  } else if (params.feed === "custom_season") {
    variables.season = params.customSeason || curSeason;
    variables.seasonYear = params.customYear || curYear;
    variables.sort = ["POPULARITY_DESC"];
  } else {
    variables.sort = ["TRENDING_DESC", "POPULARITY_DESC"];
  }
  if (params.genre && params.genre !== "Todos") {
    variables.genre = params.genre;
  }

  const resp = await fetch("https://graphql.anilist.co", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query, variables }),
  });
  const json = await resp.json();
  const rawList: RawAniMedia[] = json?.data?.Page?.media || [];
  const items = rawList
    .map(mapBrowserAniMedia)
    .filter((x): x is CatalogMediaItem => Boolean(x));

  const heroItems = items.filter((i) => i.bannerUrl).slice(0, 8);
  if (!isEn) {
    await Promise.all(
      heroItems.map(async (h) => {
        if (h.synopsis) {
          h.synopsis = await browserTranslateToPt(h.synopsis);
        }
      }),
    );
  }

  return {
    feed: params.feed,
    titlePt: params.search
      ? isEn
        ? `Results for “${params.search}”`
        : `Resultados para “${params.search}”`
      : isEn
        ? "Trending Now"
        : "Em Alta Agora",
    subtitlePt: isEn
      ? "Synced live with AniList & MyAnimeList"
      : "Sincronizado com AniList & MyAnimeList",
    heroItems,
    items,
    hasNextPage: Boolean(json?.data?.Page?.pageInfo?.hasNextPage),
  };
}

export const api = {
  getAppLanguage: async (): Promise<AppLanguage> => {
    if (!isTauriRuntime()) {
      const saved = localStorage.getItem("yozora_lang");
      return saved === "en" ? "en" : "pt-BR";
    }
    const res = await invoke<string>("get_app_language");
    return res === "en" ? "en" : "pt-BR";
  },

  setAppLanguage: async (lang: AppLanguage): Promise<AppLanguage> => {
    localStorage.setItem("yozora_lang", lang);
    if (!isTauriRuntime()) return lang;
    const saved = await invoke<string>("set_app_language", { lang });
    return saved === "en" ? "en" : "pt-BR";
  },

  getUnifiedCatalog: (params: {
    feed: CatalogFeedKind;
    search?: string;
    genre?: string;
    customSeason?: string;
    customYear?: number;
    page?: number;
    lang?: AppLanguage;
  }) => {
    if (!isTauriRuntime()) {
      return browserFallbackCatalog(params);
    }
    return invoke<UnifiedCatalogResponse>("get_unified_catalog", {
      feed: params.feed,
      search: params.search ?? null,
      genre: params.genre ?? null,
      customSeason: params.customSeason ?? null,
      customYear: params.customYear ?? null,
      page: params.page ?? 1,
      lang: params.lang ?? "pt-BR",
    });
  },

  getUnifiedAnimeHub: async (params: {
    anilistId?: number | null;
    malId?: number | null;
    titleQuery: string;
    lang?: AppLanguage;
  }): Promise<UnifiedAnimeHub> => {
    const lang = params.lang ?? "pt-BR";
    if (!isTauriRuntime()) {
      const cat = await browserFallbackCatalog({
        feed: "trending",
        search: params.titleQuery,
        lang,
      });
      const first = cat.items[0];
      if (!first) {
        throw new Error("Anime não encontrado.");
      }
      const synEn = first.synopsis || "Synopsis not yet available.";
      const synPt =
        lang === "pt-BR" ? await browserTranslateToPt(synEn) : synEn;
      return {
        media: first,
        malScore: first.score,
        malRank: null,
        sourcePt: "Mangá",
        durationMinutes: 24,
        synonyms: [],
        synopsisPtOrEn: lang === "en" ? synEn : synPt,
        synopsisPt: synPt,
        synopsisEn: synEn,
        synopsisIsPt: lang !== "en",
        characters: [],
        relations: [],
        recommendations: cat.items.slice(1, 5),
        darkmahouSlug: null,
        darkmahouUrl: null,
        darkmahouEpisodes: [],
        nyaaTorrents: [],
        ptBrTorrentCount: 0,
        localFolderPath: `Downloads\\Yozora Animes\\${first.displayTitle}`,
        downloadedEpisodes: [],
        missingEpisodes: [],
        autoSyncEnabled: false,
      };
    }
    return invoke<UnifiedAnimeHub>("get_unified_anime_hub", {
      anilistId: params.anilistId ?? null,
      malId: params.malId ?? null,
      titleQuery: params.titleQuery,
      lang,
    });
  },

  getLiveAiringCalendar: async (): Promise<AiringDayGroup[]> => {
    if (!isTauriRuntime()) {
      const cat = await browserFallbackCatalog({ feed: "season_current" });
      const map = new Map<string, SeasonalAnime[]>();
      for (const item of cat.items) {
        if (!item.weekdayPt) continue;
        const list = map.get(item.weekdayPt) || [];
        list.push({
          anilistId: item.anilistId,
          malId: item.malId,
          malUrl: item.malUrl,
          titleRomaji: item.titleRomaji,
          titleEnglish: item.titleEnglish,
          titleNative: item.titleNative,
          coverUrl: item.coverUrl,
          bannerUrl: item.bannerUrl,
          statusPt: item.statusPt,
          rawStatus: item.rawStatus,
          totalEpisodes: item.totalEpisodes,
          nextEpisode: item.nextEpisode,
          nextAiringAt: item.nextAiringAt,
          weekdayPt: item.weekdayPt,
          airingTimeBrt: item.airingTimeBrt,
          score: item.score,
          studio: item.studio,
          genres: item.genresPt,
          format: item.formatPt,
          season: item.season,
          seasonYear: item.seasonYear,
          synopsis: item.synopsis,
          matchedSlug: null,
        });
        map.set(item.weekdayPt, list);
      }
      return Array.from(map.entries()).map(([weekday, items]) => ({
        weekday,
        items,
      }));
    }
    return invoke<AiringDayGroup[]>("get_live_airing_calendar");
  },

  getPanoramicWallpapers: async (): Promise<WallpaperItem[]> => {
    if (!isTauriRuntime()) {
      const cat = await browserFallbackCatalog({ feed: "trending" });
      return cat.heroItems.map((h) => ({
        id: String(h.anilistId),
        title: h.titleRomaji,
        subtitle: h.titleEnglish || h.seasonLabelPt,
        imageUrl: h.bannerUrl!,
        coverUrl: h.coverUrl,
        malId: h.malId,
        matchedSlug: null,
        score: h.score,
      }));
    }
    return invoke<WallpaperItem[]>("get_panoramic_wallpapers");
  },

  scanAnimeLibrary: async (): Promise<LocalLibraryFolderItem[]> => {
    if (!isTauriRuntime()) return [];
    return invoke<LocalLibraryFolderItem[]>("scan_anime_library");
  },

  setAnimeAutoSync: (params: {
    anilistId?: number | null;
    malId?: number | null;
    animeTitle: string;
    coverUrl?: string | null;
    darkmahouSlug?: string | null;
    customRootDir?: string | null;
    enabled: boolean;
  }) =>
    invoke<AutoSyncRule>("set_anime_auto_sync", {
      anilistId: params.anilistId ?? null,
      malId: params.malId ?? null,
      animeTitle: params.animeTitle,
      coverUrl: params.coverUrl ?? null,
      darkmahouSlug: params.darkmahouSlug ?? null,
      customRootDir: params.customRootDir ?? null,
      enabled: params.enabled,
    }),

  runLibraryAutoSync: (onlyRuleKey?: string | null) =>
    invoke<AutoSyncRunSummary>("run_library_auto_sync", {
      onlyRuleKey: onlyRuleKey ?? null,
    }),

  resolveEpisodeLink: (
    url: string,
    linkId: string | null = null,
    openTorrent = false,
  ) =>
    invoke<BypassResult>("resolve_episode_link", {
      url,
      linkId,
      openTorrent,
    }),

  openExternalLink: (targetUrl: string) => {
    if (!isTauriRuntime()) {
      window.open(targetUrl, "_blank", "noopener,noreferrer");
      return Promise.resolve();
    }
    return invoke<void>("open_external_link", { targetUrl });
  },

  openFolderInExplorer: (folderPath: string) =>
    invoke<void>("open_folder_in_explorer", { folderPath }),

  p2pGetDefaultDir: () => {
    if (!isTauriRuntime()) return Promise.resolve("Downloads\\Yozora Animes");
    return invoke<string>("p2p_get_default_dir");
  },

  p2pSetDefaultDir: (path: string) =>
    invoke<string>("p2p_set_default_dir", { path }),

  p2pAddDownload: (params: {
    magnetOrUrl: string;
    animeTitle: string;
    episodeLabel?: string | null;
    episodeNumber?: number | null;
    coverUrl?: string | null;
    customRootDir?: string | null;
    exactTargetFolder?: string | null;
  }) =>
    invoke<P2pDownloadItem>("p2p_add_download", {
      magnetOrUrl: params.magnetOrUrl,
      animeTitle: params.animeTitle,
      episodeLabel: params.episodeLabel ?? null,
      episodeNumber: params.episodeNumber ?? null,
      coverUrl: params.coverUrl ?? null,
      customRootDir: params.customRootDir ?? null,
      exactTargetFolder: params.exactTargetFolder ?? null,
    }),

  p2pDownloadFullAnime: (params: {
    slugOrUrl?: string | null;
    fallbackTitle: string;
    malId?: number | null;
    coverUrl?: string | null;
    preferredCodec?: string | null;
    customRootDir?: string | null;
    exactTargetFolder?: string | null;
    lang?: AppLanguage;
  }) =>
    invoke<BatchEnqueueResult>("p2p_download_full_anime", {
      slugOrUrl: params.slugOrUrl ?? null,
      fallbackTitle: params.fallbackTitle,
      malId: params.malId ?? null,
      coverUrl: params.coverUrl ?? null,
      preferredCodec: params.preferredCodec ?? null,
      customRootDir: params.customRootDir ?? null,
      exactTargetFolder: params.exactTargetFolder ?? null,
      lang: params.lang ?? null,
    }),

  p2pGetSnapshot: (): Promise<P2pSessionSnapshot> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({
        defaultDownloadDir: "Downloads\\Yozora Animes",
        activeCount: 0,
        queuedCount: 0,
        completedCount: 0,
        totalDownloadBps: 0,
        totalUploadBps: 0,
        items: [],
      });
    }
    return invoke<P2pSessionSnapshot>("p2p_get_snapshot");
  },

  p2pPause: (id: number) => invoke<void>("p2p_pause", { id }),

  p2pResume: (id: number) => invoke<void>("p2p_resume", { id }),

  p2pRemove: (id: number, deleteFiles = false) =>
    invoke<void>("p2p_remove", { id, deleteFiles }),

  // --- Player embutido (libmpv) + streaming sem disco ---
  playerAvailability: () =>
    isTauriRuntime()
      ? invoke<PlayerAvailability>("player_availability")
      : Promise.resolve({ available: false, reason: "Fora do app", version: null } as PlayerAvailability),
  playerOpen: (req: PlayerOpenRequest) => invoke<PlayerOpened>("player_open", { req }),
  playerCommand: (action: string, value?: string | number | boolean | null) =>
    invoke<void>("player_command", { action, value: value ?? null }),
  playerSetLayout: (video: HoleRect, holes: HoleRect[]) =>
    invoke<void>("player_set_layout", {
      video: { x: video.x, y: video.y, w: video.w, h: video.h },
      holes,
    }),
  playerClose: () => (isTauriRuntime() ? invoke<void>("player_close") : Promise.resolve()),
  playerSetFullscreen: (on: boolean) => invoke<void>("player_set_fullscreen", { on }),
  playerFindEpisodeFile: (folder: string, episode: number) =>
    invoke<string | null>("player_find_episode_file", { folder, episode }),
  watchProgressList: () =>
    isTauriRuntime() ? invoke<WatchProgress[]>("watch_progress_list") : Promise.resolve([] as WatchProgress[]),
  watchHistoryRemove: (key: string) => invoke<boolean>("watch_history_remove", { key }),
  /** Episódios de um torrent na ordem de assistir (só metadados, nada é baixado). */
  streamPackList: (magnet: string) => invoke<PackListing>("stream_pack_list", { magnet }),
  /** Mesmo para um torrent da aba Downloads. */
  streamPackListP2p: (infoHash: string) => invoke<PackListing>("stream_pack_list_p2p", { infoHash }),
  /** "Continuar assistindo": um item por obra, mais recentes primeiro. */
  watchContinueList: (category: WatchCategory) =>
    isTauriRuntime()
      ? invoke<WatchProgress[]>("watch_continue_list", { category })
      : Promise.resolve([] as WatchProgress[]),
  streamKeep: (target: KeepTarget) =>
    invoke<void>("stream_keep", {
      folder: target.folder,
      title: target.title,
      episodeLabel: target.episodeLabel ?? null,
      episodeNumber: target.episodeNumber ?? null,
      coverUrl: target.coverUrl ?? null,
    }),
  // --- Atualização, feedback, log e sistema ---
  appVersion: () => (isTauriRuntime() ? invoke<string>("app_version") : Promise.resolve("dev")),
  updateCheck: () => invoke<UpdateInfo | null>("update_check"),
  updateInstall: (info: UpdateInfo) => invoke<void>("update_install", { info }),
  updateTakeNotes: () =>
    isTauriRuntime() ? invoke<UpdateInfo | null>("update_take_notes") : Promise.resolve(null),
  feedbackDiagnostics: () => invoke<string>("feedback_diagnostics"),
  feedbackBuild: (p: { kind: string; title: string; description: string; steps: string; diagnostics: string | null }) =>
    invoke<FeedbackDraft>("feedback_build", p),
  logFrontendError: (message: string) =>
    isTauriRuntime() ? invoke<void>("log_frontend_error", { message }).catch(() => {}) : Promise.resolve(),
  logsFolderPath: () => invoke<string | null>("logs_folder_path"),
  appSetAutostart: (enabled: boolean) => invoke<boolean>("app_set_autostart", { enabled }),
  onUpdateProgress: (h: (p: UpdateProgress) => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen<UpdateProgress>("update-progress", (e) => h(e.payload)) : Promise.resolve(() => {}),
  onUpdateCheckRequested: (h: () => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen("update-check-requested", () => h()) : Promise.resolve(() => {}),
  onAppVisibility: (h: (p: { visible: boolean }) => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen<{ visible: boolean }>("app-visibility", (e) => h(e.payload)) : Promise.resolve(() => {}),

  appSettingsGet: () => invoke<AppSettings>("app_settings_get"),
  appSettingsSet: (patch: Record<string, unknown>) => invoke<AppSettings>("app_settings_set", { patch }),
  onPlayerState: (h: (s: PlayerStateSnapshot) => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen<PlayerStateSnapshot>("player-state", (e) => h(e.payload)) : Promise.resolve(() => {}),
  onPlayerInput: (h: (i: HostInput) => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen<HostInput>("player-input", (e) => h(e.payload)) : Promise.resolve(() => {}),
  onPlayerEnded: (h: (p: { reason: number; error: number }) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<{ reason: number; error: number }>("player-ended", (e) => h(e.payload))
      : Promise.resolve(() => {}),
  onPlayerSkip: (h: (p: { intervals: SkipInterval[] }) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<{ intervals: SkipInterval[] }>("player-skip", (e) => h(e.payload))
      : Promise.resolve(() => {}),
  onStreamProgress: (h: (p: StreamProgress) => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen<StreamProgress>("stream-progress", (e) => h(e.payload)) : Promise.resolve(() => {}),
  /** Player fechou (posição já gravada): bom momento para atualizar o "Continuar assistindo". */
  onPlayerClosed: (h: () => void): Promise<UnlistenFn> =>
    isTauriRuntime() ? listen("player-closed", () => h()) : Promise.resolve(() => {}),
  /** Só dev: `YOZORA_PLAYER_UI=<vídeo>` pede para abrir o player pela interface. */
  onDevOpenPlayer: (h: (p: { path: string; startAt: number }) => void): Promise<UnlistenFn> =>
    isTauriRuntime()
      ? listen<{ path: string; startAt: number }>("dev-open-player", (e) => h(e.payload))
      : Promise.resolve(() => {}),

  // --- Exclusões (sempre Lixeira, só dentro das pastas de mídia) ---
  mangaCbzRemoveJob: (jobId: string) =>
    invoke<CbzDownloadJob[]>("manga_cbz_remove_job", { jobId }),
  mangaDeleteOfflineFolder: (path: string) =>
    invoke<void>("manga_delete_offline_folder", { path }),
  libraryDeleteAnimeFolder: (path: string) =>
    invoke<void>("library_delete_anime_folder", { path }),
  seriesStopTracking: (imdbId: string) =>
    invoke<boolean>("series_stop_tracking", { imdbId }),
  deleteEpisodeFile: (path: string) => invoke<void>("delete_episode_file", { path }),
  translationClearCache: () => invoke<number>("translation_clear_cache"),

  /** Tira da lista os concluídos (arquivos ficam no disco). Devolve quantos saíram. */
  p2pClearCompleted: () => invoke<number>("p2p_clear_completed"),

  /** Torrents, nota MAL, DarkMahou e sinopse PT de um hub aberto pelo núcleo. */
  onAnimeHubSources: (
    handler: (payload: AnimeHubSourcesEvent) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<AnimeHubSourcesEvent>("anime-hub-sources", (e) => handler(e.payload));
  },

  /** Disparado uma única vez por download realmente concluído nesta sessão. */
  onP2pDownloadCompleted: (
    handler: (payload: P2pDownloadCompletedEvent) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<P2pDownloadCompletedEvent>("p2p-download-completed", (e) =>
      handler(e.payload),
    );
  },

  onShortlinkProgress: (
    handler: (payload: ShortlinkProgressEvent) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<ShortlinkProgressEvent>("shortlink-progress", (e) =>
      handler(e.payload),
    );
  },

  onShortlinkResolved: (
    handler: (payload: ShortlinkResolvedEvent) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<ShortlinkResolvedEvent>("shortlink-resolved", (e) =>
      handler(e.payload),
    );
  },

  onP2pTick: (
    handler: (snapshot: P2pSessionSnapshot) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<P2pSessionSnapshot>("p2p-downloads-tick", (e) =>
      handler(e.payload),
    );
  },

  // --- Cinema (IMDb PT-BR + Multi-Source Torrents + Auto PT-BR Subtitles) ---
  getCinemaCatalog: (params: {
    feed: CinemaFeedKind;
    search?: string;
    genre?: string;
    page?: number;
    lang?: AppLanguage;
  }): Promise<CinemaCatalogResponse> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({
        feed: params.feed,
        title: params.lang === "en" ? "Movies & Series" : "Filmes & Séries",
        subtitle: params.lang === "en" ? "IMDb" : "IMDb PT-BR",
        heroItems: [],
        items: [],
        page: params.page ?? 1,
        hasNextPage: false,
      });
    }
    return invoke<CinemaCatalogResponse>("get_cinema_catalog", {
      feed: params.feed,
      search: params.search ?? null,
      genre: params.genre ?? null,
      page: params.page ?? 1,
      lang: params.lang ?? "pt-BR",
    });
  },

  getCinemaWallpapers: (lang: AppLanguage = "pt-BR"): Promise<WallpaperItem[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<WallpaperItem[]>("get_cinema_wallpapers", { lang });
  },

  getCinemaMeta: (params: {
    imdbId: string;
    mediaType: string;
    lang?: AppLanguage;
    fallbackTitle?: string | null;
    fallbackYear?: string | null;
    fallbackPoster?: string | null;
    sourceSite?: string | null;
    sourcePageUrl?: string | null;
    uploadSeason?: number | null;
  }): Promise<CinemaMetaDetail> =>
    invoke<CinemaMetaDetail>("get_cinema_meta", {
      imdbId: params.imdbId,
      mediaType: params.mediaType,
      lang: params.lang ?? "pt-BR",
      fallbackTitle: params.fallbackTitle ?? null,
      fallbackYear: params.fallbackYear ?? null,
      fallbackPoster: params.fallbackPoster ?? null,
      sourceSite: params.sourceSite ?? null,
      sourcePageUrl: params.sourcePageUrl ?? null,
      uploadSeason: params.uploadSeason ?? null,
    }),

  getCinemaTorrents: (params: {
    imdbId: string;
    mediaType: string;
    titlePt: string;
    titleOriginal: string;
    year?: string | null;
    season?: number | null;
    episode?: number | null;
    sourceSite?: string | null;
    sourcePageUrl?: string | null;
    lang?: AppLanguage;
  }): Promise<CinemaTorrentsSummary> =>
    invoke<CinemaTorrentsSummary>("get_cinema_torrents", {
      imdbId: params.imdbId,
      mediaType: params.mediaType,
      titlePt: params.titlePt,
      titleOriginal: params.titleOriginal,
      year: params.year ?? null,
      season: params.season ?? null,
      episode: params.episode ?? null,
      sourceSite: params.sourceSite ?? null,
      sourcePageUrl: params.sourcePageUrl ?? null,
      lang: params.lang ?? null,
    }),

  getCinemaHub: (params: {
    imdbId: string;
    mediaType: string;
    season?: number | null;
    episode?: number | null;
    lang?: AppLanguage;
  }): Promise<CinemaHubDetail> =>
    invoke<CinemaHubDetail>("get_cinema_hub", {
      imdbId: params.imdbId,
      mediaType: params.mediaType,
      season: params.season ?? null,
      episode: params.episode ?? null,
      lang: params.lang ?? "pt-BR",
    }),

  cinemaDownloadTorrent: (params: {
    magnetUri: string;
    imdbId: string;
    mediaType: string;
    title: string;
    releaseTitle: string;
    qualityLabel: string;
    season?: number | null;
    episode?: number | null;
    coverUrl?: string | null;
    autoSubtitlePtbr: boolean;
    customRootDir?: string | null;
    lang?: AppLanguage;
  }): Promise<CinemaDownloadResult> =>
    invoke<CinemaDownloadResult>("cinema_download_torrent", {
      magnetUri: params.magnetUri,
      imdbId: params.imdbId,
      mediaType: params.mediaType,
      title: params.title,
      releaseTitle: params.releaseTitle,
      qualityLabel: params.qualityLabel,
      season: params.season ?? null,
      episode: params.episode ?? null,
      coverUrl: params.coverUrl ?? null,
      autoSubtitlePtbr: params.autoSubtitlePtbr,
      customRootDir: params.customRootDir ?? null,
      lang: params.lang ?? null,
    }),

  cinemaDownloadSubtitleOnly: (params: {
    imdbId: string;
    mediaType: string;
    title: string;
    releaseTitle?: string | null;
    season?: number | null;
    episode?: number | null;
    customRootDir?: string | null;
    lang?: AppLanguage;
  }): Promise<DownloadedSubtitleResult | null> =>
    invoke<DownloadedSubtitleResult | null>("cinema_download_subtitle_only", {
      imdbId: params.imdbId,
      mediaType: params.mediaType,
      title: params.title,
      releaseTitle: params.releaseTitle ?? null,
      season: params.season ?? null,
      episode: params.episode ?? null,
      customRootDir: params.customRootDir ?? null,
      lang: params.lang ?? null,
    }),

  prefetchAnimeHubs: (
    items: Array<{ anilistId?: number | null; malId?: number | null; titleQuery: string }>,
    lang: AppLanguage = "pt-BR",
  ): Promise<void> => {
    if (!isTauriRuntime() || items.length === 0) return Promise.resolve();
    return invoke<void>("prefetch_anime_hubs", { items, lang }).catch(() => {});
  },

  prefetchCinemaItems: (
    items: Array<{
      imdbId: string;
      mediaType: string;
      titlePt: string;
      titleOriginal: string;
      year?: string | null;
      posterUrl?: string | null;
      sourceSite?: string | null;
      sourcePageUrl?: string | null;
      uploadSeason?: number | null;
    }>,
    lang: AppLanguage = "pt-BR",
  ): Promise<void> => {
    if (!isTauriRuntime() || items.length === 0) return Promise.resolve();
    return invoke<void>("prefetch_cinema_items", { items, lang }).catch(() => {});
  },

  getCinemaSchedule: (lang: AppLanguage = "pt-BR"): Promise<CinemaScheduleResponse> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ upcomingSeries: [], upcomingMovies: [] });
    }
    return invoke<CinemaScheduleResponse>("get_cinema_schedule", { lang });
  },

  getSeriesFolderStatus: (params: {
    imdbId: string;
    titlePt: string;
    titleOriginal: string;
    posterUrl?: string | null;
    season: number;
    airedEpisodes: number[];
    nextEpisodeLabelPt?: string | null;
    nextEpisodeLabelEn?: string | null;
  }): Promise<SeriesFolderStatus> =>
    invoke<SeriesFolderStatus>("get_series_folder_status", {
      imdbId: params.imdbId,
      titlePt: params.titlePt,
      titleOriginal: params.titleOriginal,
      posterUrl: params.posterUrl ?? null,
      season: params.season,
      airedEpisodes: params.airedEpisodes,
      nextEpisodeLabelPt: params.nextEpisodeLabelPt ?? null,
      nextEpisodeLabelEn: params.nextEpisodeLabelEn ?? null,
    }),

  listTrackedSeriesFolders: (): Promise<SeriesFolderStatus[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<SeriesFolderStatus[]>("list_tracked_series_folders");
  },

  setSeriesAutoSync: (params: {
    imdbId: string;
    title: string;
    titleOriginal: string;
    posterUrl?: string | null;
    season: number;
    autoSubtitlePtbr: boolean;
    customRootDir?: string | null;
    enabled: boolean;
  }): Promise<SeriesAutoSyncRule> =>
    invoke<SeriesAutoSyncRule>("set_series_auto_sync", {
      imdbId: params.imdbId,
      title: params.title,
      titleOriginal: params.titleOriginal,
      posterUrl: params.posterUrl ?? null,
      season: params.season,
      autoSubtitlePtbr: params.autoSubtitlePtbr,
      customRootDir: params.customRootDir ?? null,
      enabled: params.enabled,
    }),

  downloadMissingSeriesEpisodes: (params: {
    imdbId: string;
    titlePt: string;
    titleOriginal: string;
    year?: string | null;
    posterUrl?: string | null;
    season: number;
    airedEpisodes?: number[] | null;
    autoSubtitlePtbr: boolean;
    customRootDir?: string | null;
    lang?: AppLanguage;
  }): Promise<SeriesBatchResult> =>
    invoke<SeriesBatchResult>("download_missing_series_episodes", {
      imdbId: params.imdbId,
      titlePt: params.titlePt,
      titleOriginal: params.titleOriginal,
      year: params.year ?? null,
      posterUrl: params.posterUrl ?? null,
      season: params.season,
      airedEpisodes: params.airedEpisodes ?? null,
      autoSubtitlePtbr: params.autoSubtitlePtbr,
      customRootDir: params.customRootDir ?? null,
      lang: params.lang ?? null,
    }),

  runSeriesAutoSync: (): Promise<SeriesAutoSyncSummary> =>
    invoke<SeriesAutoSyncSummary>("run_series_auto_sync"),

  // =========================================================================
  // MANGA / MANHWA / MANHUA + READER + CBZ + AI SPEECH-BUBBLE OCR TRANSLATOR
  // =========================================================================
  getMangaCatalog: (params: {
    feed: MangaFeedKind | string;
    search?: string;
    genre?: string;
    status?: string;
    page?: number;
    lang?: AppLanguage;
  }): Promise<MangaCatalogResponse> =>
    invoke<MangaCatalogResponse>("get_manga_catalog", {
      feed: params.feed,
      search: params.search ?? null,
      genre: params.genre ?? null,
      status: params.status ?? null,
      page: params.page ?? 1,
      lang: params.lang ?? null,
    }),

  getMangaScheduleUpdates: (): Promise<MangaScheduleUpdateItem[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<MangaScheduleUpdateItem[]>("get_manga_schedule_updates");
  },

  getMangaSchedulePage: (params: {
    page?: number;
    perPage?: number;
    search?: string;
    statusFilter?: string;
    checkLive?: boolean;
  }): Promise<MangaSchedulePageResponse> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({
        items: [],
        totalMatched: 0,
        totalSavedMangas: 0,
        page: 1,
        perPage: 24,
        hasNextPage: false,
      });
    }
    return invoke<MangaSchedulePageResponse>("get_manga_schedule_page", {
      page: params.page ?? 1,
      perPage: params.perPage ?? 24,
      search: params.search ?? null,
      statusFilter: params.statusFilter ?? null,
      checkLive: params.checkLive ?? false,
    });
  },

  getMediaDownloadDirs: (): Promise<MediaDownloadDirs> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ animeDir: "", cinemaDir: "", mangaDir: "" });
    }
    return invoke<MediaDownloadDirs>("get_media_download_dirs");
  },

  setCinemaDownloadDir: (folderPath: string): Promise<string> =>
    invoke<string>("set_cinema_download_dir", { folderPath }),

  setMangaDownloadDir: (folderPath: string): Promise<string> =>
    invoke<string>("set_manga_download_dir", { folderPath }),

  getCoverCacheStats: (): Promise<CoverCacheStats> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({ cachedFiles: 0, totalBytes: 0, cacheDir: "" });
    }
    return invoke<CoverCacheStats>("get_cover_cache_stats");
  },

  clearCoverCache: (): Promise<number> => invoke<number>("clear_cover_cache"),

  mangaCbzStartBatch: (params: {
    mangaTitle: string;
    coverUrl?: string | null;
    chapters: BatchCbzChapterReq[];
    customRootDir?: string | null;
  }): Promise<CbzDownloadJob> =>
    invoke<CbzDownloadJob>("manga_cbz_start_batch", {
      mangaTitle: params.mangaTitle,
      coverUrl: params.coverUrl ?? null,
      chapters: params.chapters,
      customRootDir: params.customRootDir ?? null,
    }),

  mangaCbzGetJobs: (): Promise<CbzDownloadJob[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<CbzDownloadJob[]>("manga_cbz_get_jobs");
  },

  mangaCbzCancelJob: (jobId: string): Promise<boolean> =>
    invoke<boolean>("manga_cbz_cancel_job", { jobId }),

  mangaCbzClearFinished: (): Promise<CbzDownloadJob[]> =>
    invoke<CbzDownloadJob[]>("manga_cbz_clear_finished"),

  mangaScanOfflineLibrary: (
    customRootDir?: string | null,
  ): Promise<OfflineMangaFolder[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<OfflineMangaFolder[]>("manga_scan_offline_library", {
      customRootDir: customRootDir ?? null,
    });
  },

  mangaFindOfflineChapters: (
    mangaTitle: string,
    aliases?: string[],
  ): Promise<OfflineCbzChapter[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<OfflineCbzChapter[]>("manga_find_offline_chapters", {
      mangaTitle,
      aliases: aliases ?? null,
    });
  },

  mangaGetCbzPages: (cbzPath: string): Promise<MangaChapterPagesResponse> =>
    invoke<MangaChapterPagesResponse>("manga_get_cbz_pages", { cbzPath }),

  mobileSyncGetStatus: (): Promise<MobileSyncStatus> =>
    invoke<MobileSyncStatus>("mobile_sync_get_status"),

  mobileSyncStart: (port?: number): Promise<MobileSyncStatus> =>
    invoke<MobileSyncStatus>("mobile_sync_start", { port: port ?? null }),

  mobileSyncStop: (): Promise<MobileSyncStatus> =>
    invoke<MobileSyncStatus>("mobile_sync_stop"),

  mobileSyncRegeneratePin: (): Promise<MobileSyncStatus> =>
    invoke<MobileSyncStatus>("mobile_sync_regenerate_pin"),

  listenMangaCbzDownloads: (
    cb: (jobs: CbzDownloadJob[]) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<CbzDownloadJob[]>("manga-cbz-downloads-tick", (e) =>
      cb(e.payload),
    );
  },

  listenMobileSyncUpdated: (
    cb: (ev: { deviceName: string; added: number; updated: number; syncedAt: string }) => void,
  ): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) return Promise.resolve(() => {});
    return listen<{ deviceName: string; added: number; updated: number; syncedAt: string }>(
      "mobile-sync-updated",
      (e) => cb(e.payload),
    );
  },

  getMangaHub: (params: {
    anilistId?: number | null;
    titleQuery: string;
    sourceHint?: string | null;
    sourceUrl?: string | null;
    fallbackCover?: string | null;
    lang?: AppLanguage;
  }): Promise<MangaHubDetail> =>
    invoke<MangaHubDetail>("get_manga_hub", {
      anilistId: params.anilistId ?? null,
      titleQuery: params.titleQuery,
      sourceHint: params.sourceHint ?? null,
      sourceUrl: params.sourceUrl ?? null,
      fallbackCover: params.fallbackCover ?? null,
      lang: params.lang ?? null,
    }),

  getMangaChapterPages: (
    sourceId: string,
    chapterUrl: string,
  ): Promise<MangaChapterPagesResponse> =>
    invoke<MangaChapterPagesResponse>("get_manga_chapter_pages", {
      sourceId,
      chapterUrl,
    }),

  getMangaPageDataUrl: (imageUrl: string, referer: string): Promise<string> =>
    invoke<string>("get_manga_page_data_url", { imageUrl, referer }),

  downloadMangaChapterCbz: (params: {
    mangaTitle: string;
    chapterTitle: string;
    sourceId: string;
    chapterUrl: string;
    customRootDir?: string | null;
  }): Promise<CbzDownloadResult> =>
    invoke<CbzDownloadResult>("download_manga_chapter_cbz", {
      mangaTitle: params.mangaTitle,
      chapterTitle: params.chapterTitle,
      sourceId: params.sourceId,
      chapterUrl: params.chapterUrl,
      customRootDir: params.customRootDir ?? null,
    }),

  getOcrStatus: (): Promise<OcrEngineStatus> =>
    invoke<OcrEngineStatus>("get_ocr_status"),

  translateMangaPageBubbles: (params: {
    mangaTitle: string;
    imageUrl: string;
    referer: string;
    targetLang?: AppLanguage;
    prevImageUrl?: string | null;
    nextImageUrl?: string | null;
  }): Promise<MangaPageTranslationResult> =>
    invoke<MangaPageTranslationResult>("translate_manga_page_bubbles", {
      mangaTitle: params.mangaTitle,
      imageUrl: params.imageUrl,
      referer: params.referer,
      targetLang: params.targetLang ?? "pt-BR",
      prevImageUrl: params.prevImageUrl ?? null,
      nextImageUrl: params.nextImageUrl ?? null,
    }),

  // =========================================================================
  // UNIFIED FAVORITES, CUSTOM LISTS, WATCH/READ TRACKER, MIHON & CLOUD SYNC
  // =========================================================================
  libraryGetState: (): Promise<LibraryStateSnapshot> => {
    if (!isTauriRuntime()) {
      return Promise.resolve({
        customLists: [],
        settings: {
          autoSaveProgress: true,
          livingCoversEnabled: true,
          ocrAutoTranslateScroll: false,
          translatorProvider: "builtin",
          translatorApiKey: null,
          translatorEndpoint: null,
          translatorModel: null,
        },
        stats: {
          totalEntries: 0,
          totalFavorites: 0,
          animeCount: 0,
          movieCount: 0,
          seriesCount: 0,
          mangaCount: 0,
          completedCount: 0,
          totalUnitsCompleted: 0,
          customListsCount: 0,
          cloudAccountsCount: 0,
          lastUpdatedAt: "",
        },
        cloudAccounts: [],
      });
    }
    return invoke<LibraryStateSnapshot>("library_get_state");
  },

  libraryQueryEntries: (params: {
    mediaKind?: string;
    listId?: string;
    favoritesOnly?: boolean;
    watchStatus?: string;
    search?: string;
    sortBy?: string;
    sortDir?: "asc" | "desc";
    page?: number;
    perPage?: number;
  }): Promise<LibraryPageResponse> =>
    invoke<LibraryPageResponse>("library_query_entries", {
      mediaKind: params.mediaKind ?? null,
      listId: params.listId ?? null,
      favoritesOnly: params.favoritesOnly ?? false,
      watchStatus: params.watchStatus ?? null,
      search: params.search ?? null,
      sortBy: params.sortBy ?? null,
      sortDir: params.sortDir ?? null,
      page: params.page ?? 1,
      perPage: params.perPage ?? 36,
    }),

  libraryListAllManga: (): Promise<LibraryEntry[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<LibraryEntry[]>("library_list_all_manga");
  },

  libraryFindMangaEntry: (params: {
    title: string;
    titleAlt?: string | null;
    anilistId?: number | null;
    malId?: number | null;
    sourceUrl?: string | null;
    aliases?: string[] | null;
  }): Promise<LibraryEntry | null> => {
    if (!isTauriRuntime()) return Promise.resolve(null);
    return invoke<LibraryEntry | null>("library_find_manga_entry", {
      title: params.title,
      titleAlt: params.titleAlt ?? null,
      anilistId: params.anilistId ?? null,
      malId: params.malId ?? null,
      sourceUrl: params.sourceUrl ?? null,
      aliases: params.aliases ?? null,
    });
  },

  libraryGetEntry: (entryKey: string): Promise<LibraryEntry | null> => {
    if (!isTauriRuntime()) return Promise.resolve(null);
    return invoke<LibraryEntry | null>("library_get_entry", { entryKey });
  },

  libraryUpsertEntry: (input: UpsertEntryInput): Promise<LibraryEntry> =>
    invoke<LibraryEntry>("library_upsert_entry", { input }),

  libraryRemoveEntry: (entryKey: string): Promise<void> =>
    invoke<void>("library_remove_entry", { entryKey }),

  libraryToggleUnit: (params: {
    input: UpsertEntryInput;
    unitId: string;
    unitNumber?: number | null;
    unitLabel?: string | null;
    completed: boolean;
  }): Promise<LibraryEntry> =>
    invoke<LibraryEntry>("library_toggle_unit", {
      input: params.input,
      unitId: params.unitId,
      unitNumber: params.unitNumber ?? null,
      unitLabel: params.unitLabel ?? null,
      completed: params.completed,
    }),

  libraryMarkUnitsBatch: (params: {
    input: UpsertEntryInput;
    unitIds: string[];
    markCompleted: boolean;
    markStatusCompleted?: boolean;
  }): Promise<LibraryEntry> =>
    invoke<LibraryEntry>("library_mark_units_batch", {
      input: params.input,
      unitIds: params.unitIds,
      markCompleted: params.markCompleted,
      markStatusCompleted: params.markStatusCompleted ?? false,
    }),

  libraryCreateList: (name: string, color?: string): Promise<CustomList> =>
    invoke<CustomList>("library_create_list", { name, color: color ?? null }),

  libraryDeleteList: (listId: string): Promise<void> =>
    invoke<void>("library_delete_list", { listId }),

  libraryUpdateSettings: (settings: LibrarySettings): Promise<LibrarySettings> =>
    invoke<LibrarySettings>("library_update_settings", { settings }),

  libraryImportMihonBackup: (
    filePath: string,
    onlyFavorites = true,
  ): Promise<MihonImportReport> =>
    invoke<MihonImportReport>("library_import_mihon_backup", {
      filePath,
      onlyFavorites,
    }),

  libraryRepairCovers: (maxEntries = 150): Promise<CoverRepairReport> =>
    invoke<CoverRepairReport>("library_repair_covers", { maxEntries }),

  libraryExportBackupFile: (filePath: string): Promise<number> =>
    invoke<number>("library_export_backup_file", { filePath }),

  libraryImportBackupFile: (filePath: string): Promise<BackupRestoreResult> =>
    invoke<BackupRestoreResult>("library_import_backup_file", { filePath }),

  cloudListProviders: (): Promise<CloudProviderCatalogItem[]> =>
    invoke<CloudProviderCatalogItem[]>("cloud_list_providers"),

  cloudDetectLocalFolders: (): Promise<DetectedLocalCloudFolder[]> =>
    invoke<DetectedLocalCloudFolder[]>("cloud_detect_local_folders"),

  cloudConnectOauthPkce: (
    provider: string,
    clientId: string,
    clientSecret?: string,
    displayName?: string,
  ): Promise<CloudAccountConfig> =>
    invoke<CloudAccountConfig>("cloud_connect_oauth_pkce", {
      provider,
      clientId,
      clientSecret: clientSecret ?? null,
      displayName: displayName ?? null,
    }),

  cloudSaveAccount: (
    account: CloudAccountConfig,
  ): Promise<CloudAccountConfig[]> =>
    invoke<CloudAccountConfig[]>("cloud_save_account", { account }),

  cloudRemoveAccount: (accountId: string): Promise<CloudAccountConfig[]> =>
    invoke<CloudAccountConfig[]>("cloud_remove_account", { accountId }),

  cloudCheckQuota: (accountId: string): Promise<CloudQuotaStatus> =>
    invoke<CloudQuotaStatus>("cloud_check_quota", { accountId }),

  cloudSyncUpload: (accountId: string): Promise<CloudSyncResult> =>
    invoke<CloudSyncResult>("cloud_sync_upload", { accountId }),

  cloudSyncAllAccounts: (): Promise<CloudSyncResult[]> => {
    if (!isTauriRuntime()) return Promise.resolve([]);
    return invoke<CloudSyncResult[]>("cloud_sync_all_accounts");
  },

  cloudSyncRestore: (accountId: string): Promise<BackupRestoreResult> =>
    invoke<BackupRestoreResult>("cloud_sync_restore", { accountId }),
};
