import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "framer-motion";
import { RefreshCw } from "lucide-react";
import { AnimeCard, AnimeCardSkeleton } from "./components/AnimeCard";
import { AnimeDetailModal } from "./components/AnimeDetailModal";
import { CinemaDetailModal } from "./components/CinemaDetailModal";
import { CinemaView } from "./components/CinemaView";
import { DownloadsView } from "./components/DownloadsView";
import { HeroSpotlight } from "./components/HeroSpotlight";
import { LibraryView } from "./components/LibraryView";
import { MangaDetailModal } from "./components/MangaDetailModal";
import { MangaReaderModal } from "./components/MangaReaderModal";
import {
  buildMangaLibraryLookup,
  findTrackedManga,
  isOfficialHdCoverUrl,
  MangaView,
  normalizeMangaLookup,
  type MangaLibraryLookup,
} from "./components/MangaView";
import { PaginationBar } from "./components/PaginationBar";
import { ScheduleView } from "./components/ScheduleView";
import { SettingsView, type SettingsTabId } from "./components/SettingsView";
import { ToastStack, type ToastItem } from "./components/ToastStack";
import { PlayerView } from "./components/player/PlayerView";
import { PackPicker } from "./components/player/PackPicker";
import { isMultiSeason, packEpisodeLabel } from "./lib/pack";
import { UpdateModal } from "./components/UpdateModal";
import { FeedbackModal } from "./components/FeedbackModal";
import type { PlayerLaunch, UpdateInfo, WatchCategory } from "./types/player";
import { ContinueWatchingRow } from "./components/ContinueWatchingRow";
import { TopNavBar } from "./components/TopNavBar";
import {
  CURATED_ANIME_WALLPAPERS,
  CURATED_CINEMA_WALLPAPERS,
  WallpaperBackdrop,
} from "./components/WallpaperBackdrop";
import { localizeGenre, uiCopy, type AppLanguage } from "./lib/i18n";
import { playDownloadNotificationSound } from "./lib/soundEngine";
import {
  applyStudioSettingsToDom,
  loadStudioSettings,
  resolveWallpaperRuleForSection,
  saveStudioSettings,
  type StudioSettings,
} from "./lib/studioSettings";
import {
  api,
  canonicalShortlinkKey,
  isTauriRuntime,
  pickFileDialog,
  pickFolderDialog,
} from "./lib/tauri";
import type {
  CatalogFeedKind,
  CatalogMediaItem,
  CbzDownloadJob,
  CinemaCatalogResponse,
  CinemaFeedKind,
  CinemaMediaItem,
  CinemaMetaDetail,
  CinemaTorrentItem,
  CinemaTorrentsSummary,
  CloudAccountConfig,
  CustomList,
  DownloadFormatLink,
  ExternalTorrentItem,
  LibraryEntry,
  LibrarySettings,
  LibraryStatsSummary,
  LocalLibraryFolderItem,
  MangaCatalogResponse,
  MangaChapterItem,
  MangaFeedKind,
  MangaHubDetail,
  MangaMediaItem,
  MediaDownloadDirs,
  NavSection,
  OfflineMangaFolder,
  P2pSessionSnapshot,
  SeriesFolderStatus,
  ShortlinkProgressEvent,
  UnifiedAnimeHub,
  UnifiedCatalogResponse,
  UpsertEntryInput,
  WallpaperItem,
  P2pDownloadItem,
} from "./types/anime";

const GENRE_VALUES = [
  { value: "Todos", pt: "Todos os gêneros" },
  { value: "Action", pt: "Ação" },
  { value: "Adventure", pt: "Aventura" },
  { value: "Fantasy", pt: "Fantasia" },
  { value: "Romance", pt: "Romance" },
  { value: "Comedy", pt: "Comédia" },
  { value: "Drama", pt: "Drama" },
  { value: "Sci-Fi", pt: "Ficção Científica" },
  { value: "Supernatural", pt: "Sobrenatural" },
  { value: "Mystery", pt: "Mistério" },
  { value: "Thriller", pt: "Suspense" },
  { value: "Slice of Life", pt: "Cotidiano" },
  { value: "Sports", pt: "Esportes" },
  { value: "Mecha", pt: "Mecha" },
  { value: "Psychological", pt: "Psicológico" },
  { value: "Horror", pt: "Terror" },
];

const YEAR_OPTIONS = Array.from({ length: 33 }, (_, i) => 2027 - i);

// "Continuar assistindo": arrays estáveis (o componente recarrega quando mudam).
const CONTINUE_ANIME: WatchCategory[] = ["anime"];
const CONTINUE_CINEMA: WatchCategory[] = ["movie", "series"];

export function App() {
  const [lang, setLang] = useState<AppLanguage>("pt-BR");
  const langRef = useRef<AppLanguage>(lang);
  useEffect(() => {
    langRef.current = lang;
  }, [lang]);
  const t = uiCopy(lang);

  const [section, setSection] = useState<NavSection>("explore");

  // Dynamic 4K Anime Sky & 4K Cinema Release Wallpapers
  const [wallpapers, setWallpapers] = useState<WallpaperItem[]>(
    CURATED_ANIME_WALLPAPERS,
  );
  const [cinemaWallpapers, setCinemaWallpapers] = useState<WallpaperItem[]>(
    CURATED_CINEMA_WALLPAPERS,
  );
  const [wallpaperIdx, setWallpaperIdx] = useState(0);
  const [cinemaWallpaperIdx, setCinemaWallpaperIdx] = useState(0);
  const [wallpaperPaused, setWallpaperPaused] = useState(false);

  // Unified Cinema (Movies & Series — IMDb) state
  const [cinemaFeed, setCinemaFeed] = useState<CinemaFeedKind>("releases");
  const [cinemaGenre, setCinemaGenre] = useState("Todos");
  const [cinemaPage, setCinemaPage] = useState(1);
  const [cinemaHasNextPage, setCinemaHasNextPage] = useState(false);
  const [cinemaHeroItems, setCinemaHeroItems] = useState<CinemaMediaItem[]>([]);
  const [cinemaItems, setCinemaItems] = useState<CinemaMediaItem[]>([]);
  const [cinemaTitle, setCinemaTitle] = useState(
    "Lançamentos e Estreias no Cinema",
  );
  const [cinemaSubtitle, setCinemaSubtitle] = useState(
    "Sincronizado com IMDb PT-BR — notas, comentários e verificação Oficial vs CAM",
  );
  const [loadingCinema, setLoadingCinema] = useState(false);
  const [cinemaError, setCinemaError] = useState<string | null>(null);
  const cinemaFetchSeq = useRef(0);
  const cinemaCatalogCache = useRef<Map<string, CinemaCatalogResponse>>(
    new Map(),
  );
  const animeCatalogCache = useRef<Map<string, UnifiedCatalogResponse>>(
    new Map(),
  );
  const cinemaMetaCache = useRef<Map<string, CinemaMetaDetail>>(new Map());
  const cinemaTorrentsCache = useRef<Map<string, CinemaTorrentsSummary>>(
    new Map(),
  );
  const prefetchedCinemaKeys = useRef<Set<string>>(new Set());

  const [previewCinema, setPreviewCinema] = useState<CinemaMediaItem | null>(
    null,
  );
  const [cinemaMeta, setCinemaMeta] = useState<CinemaMetaDetail | null>(null);
  const [loadingCinemaMeta, setLoadingCinemaMeta] = useState(false);
  const [cinemaMetaError, setCinemaMetaError] = useState<string | null>(null);
  const [cinemaTorrents, setCinemaTorrents] =
    useState<CinemaTorrentsSummary | null>(null);
  const [loadingCinemaTorrents, setLoadingCinemaTorrents] = useState(false);
  const [cinemaTorrentsError, setCinemaTorrentsError] = useState<string | null>(
    null,
  );
  const [cinemaSeason, setCinemaSeason] = useState(1);
  const [cinemaEpisode, setCinemaEpisode] = useState<number | null>(null);
  const [seriesFolderStatus, setSeriesFolderStatus] =
    useState<SeriesFolderStatus | null>(null);
  const [seriesBatchDownloading, setSeriesBatchDownloading] = useState(false);
  const cinemaMetaSeq = useRef(0);
  const cinemaTorrentSeq = useRef(0);

  // Unified Catalog & Search state
  const [feed, setFeed] = useState<CatalogFeedKind>("trending");
  const [genre, setGenre] = useState("Todos");
  const [customSeason, setCustomSeason] = useState("FALL");
  const [customYear, setCustomYear] = useState(2025);
  const [searchInput, setSearchInput] = useState("");
  const [debouncedSearch, setDebouncedSearch] = useState("");

  const [heroItems, setHeroItems] = useState<CatalogMediaItem[]>([]);
  const [catalogItems, setCatalogItems] = useState<CatalogMediaItem[]>([]);
  const [catalogTitle, setCatalogTitle] = useState("Em Alta Agora");
  const [catalogSubtitle, setCatalogSubtitle] = useState(
    "Sincronizado com AniList & MyAnimeList",
  );
  const [page, setPage] = useState(1);
  const [hasNextPage, setHasNextPage] = useState(false);
  const [loadingCatalog, setLoadingCatalog] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const fetchSeq = useRef(0);

  // Unified Anime Hub Modal
  const [previewAnime, setPreviewAnime] = useState<CatalogMediaItem | null>(null);
  const [animeHub, setAnimeHub] = useState<UnifiedAnimeHub | null>(null);
  // Player embutido aberto (null = fechado).
  const [playerLaunch, setPlayerLaunch] = useState<PlayerLaunch | null>(null);
  /** Torrent da aba Downloads esperando a escolha do episódio (pacote). */
  const [downloadPick, setDownloadPick] = useState<P2pDownloadItem | null>(null);
  // Teste ao vivo: YOZORA_PLAYER_UI=<vídeo> abre o player pela interface. O evento
  // só existe no build de debug (player::spike), então no release nada acontece.
  useEffect(() => {
    const un = api.onDevOpenPlayer(({ path, startAt }) =>
      setPlayerLaunch({
        source: { kind: "file", path },
        title: "Teste do player",
        subtitle: "Episódio 1",
        progressKey: "dev:ui-test",
        startAt,
        category: "anime",
        groupKey: "dev:ui-test",
      }),
    );
    return () => void un.then((f) => f());
  }, []);
  // Atualização: info da versão nova (ou da recém-instalada) e qual aviso mostrar.
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateModal, setUpdateModal] = useState<"update" | "whatsNew" | null>(null);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [loadingHub, setLoadingHub] = useState(false);
  const [hubError, setHubError] = useState<string | null>(null);
  const [batchDownloading, setBatchDownloading] = useState(false);

  // Unified Manga / Manhwa / Manhua Catalog, Hub & Mihon-Style Reader state
  const [mangaFeed, setMangaFeed] = useState<MangaFeedKind>("top_today");
  const [mangaGenre, setMangaGenre] = useState("Todos");
  const [mangaStatus, setMangaStatus] = useState("ALL");
  const [mangaPage, setMangaPage] = useState(1);
  const [settingsTab, setSettingsTab] = useState<SettingsTabId>("appearance");
  const [settingsTabNonce, setSettingsTabNonce] = useState(0);
  const [studioSettings, setStudioSettings] = useState<StudioSettings>(() => {
    const initial = loadStudioSettings();
    applyStudioSettingsToDom(initial);
    return initial;
  });
  const studioSettingsRef = useRef<StudioSettings>(studioSettings);
  useEffect(() => {
    studioSettingsRef.current = studioSettings;
    applyStudioSettingsToDom(studioSettings);
  }, [studioSettings]);

  const handleUpdateStudioSettings = useCallback((next: StudioSettings) => {
    setStudioSettings(next);
    saveStudioSettings(next);
    applyStudioSettingsToDom(next);
  }, []);

  const seenCompletedCbzRef = useRef<Set<string> | null>(null);
  const [mangaHasNextPage, setMangaHasNextPage] = useState(false);
  const [mangaHeroItems, setMangaHeroItems] = useState<MangaMediaItem[]>([]);
  const [mangaItems, setMangaItems] = useState<MangaMediaItem[]>([]);
  const [mangaTitle, setMangaTitle] = useState("Mangás, Manhwas & Manhuas em Alta");
  const [mangaSubtitle, setMangaSubtitle] = useState(
    "Capas e sinopses oficiais (AniList & MangaUpdates) · Leitura em 4 fontes + IA PT-BR",
  );
  const [loadingManga, setLoadingManga] = useState(false);
  const [mangaError, setMangaError] = useState<string | null>(null);
  const mangaFetchSeq = useRef(0);
  const mangaCatalogCache = useRef<Map<string, MangaCatalogResponse>>(new Map());

  const [previewManga, setPreviewManga] = useState<MangaMediaItem | null>(null);
  const [mangaHub, setMangaHub] = useState<MangaHubDetail | null>(null);
  const [loadingMangaHub, setLoadingMangaHub] = useState(false);
  const [mangaHubError, setMangaHubError] = useState<string | null>(null);
  const mangaHubSeq = useRef(0);
  const [readerSession, setReaderSession] = useState<{
    manga: MangaMediaItem;
    chapters: MangaChapterItem[];
    startIndex: number;
    entryInput: UpsertEntryInput;
  } | null>(null);

  // Unified User Library (Favorites, Custom Lists, Progress, Mihon, Cloud Sync & Living Covers)
  const [customLists, setCustomLists] = useState<CustomList[]>([]);
  const [librarySettings, setLibrarySettings] = useState<LibrarySettings>({
    autoSaveProgress: true,
    livingCoversEnabled: true,
    ocrAutoTranslateScroll: false,
    translatorProvider: "builtin",
    translatorApiKey: null,
    translatorEndpoint: null,
    translatorModel: null,
  });
  const [libraryStats, setLibraryStats] = useState<LibraryStatsSummary>({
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
  });
  const [cloudAccounts, setCloudAccounts] = useState<CloudAccountConfig[]>([]);
  const autoCloudSyncTimer = useRef<number | null>(null);
  const cloudCountRef = useRef(0);
  useEffect(() => {
    cloudCountRef.current = cloudAccounts.length;
  }, [cloudAccounts.length]);

  const scheduleAutoCloudSync = useCallback(() => {
    if (!isTauriRuntime() || cloudCountRef.current === 0) return;
    if (autoCloudSyncTimer.current !== null) {
      window.clearTimeout(autoCloudSyncTimer.current);
    }
    autoCloudSyncTimer.current = window.setTimeout(() => {
      autoCloudSyncTimer.current = null;
      void api.cloudSyncAllAccounts().catch(() => {});
    }, 3500);
  }, []);
  const [activeAnimeLibEntry, setActiveAnimeLibEntry] =
    useState<LibraryEntry | null>(null);
  const [activeCinemaLibEntry, setActiveCinemaLibEntry] =
    useState<LibraryEntry | null>(null);
  const [activeMangaLibEntry, setActiveMangaLibEntry] =
    useState<LibraryEntry | null>(null);
  const [mangaLibLookup, setMangaLibLookup] = useState<MangaLibraryLookup>(() =>
    buildMangaLibraryLookup([]),
  );

  // Local Library Folders, Tracked Series, Dedicated Media Dirs, CBZ Queue & Offline Mangas
  const [libraryFolders, setLibraryFolders] = useState<LocalLibraryFolderItem[]>([]);
  const [trackedSeries, setTrackedSeries] = useState<SeriesFolderStatus[]>([]);
  const [mediaDirs, setMediaDirs] = useState<MediaDownloadDirs>({
    animeDir: "",
    cinemaDir: "",
    mangaDir: "",
  });
  const [cbzJobs, setCbzJobs] = useState<CbzDownloadJob[]>([]);
  const [offlineMangas, setOfflineMangas] = useState<OfflineMangaFolder[]>([]);
  const [scanningLibrary, setScanningLibrary] = useState(false);
  const [p2pSnapshot, setP2pSnapshot] = useState<P2pSessionSnapshot | null>(null);
  const [progressMap, setProgressMap] = useState<
    Record<string, ShortlinkProgressEvent>
  >({});
  const [openingLinkIds, setOpeningLinkIds] = useState<Set<string>>(
    () => new Set(),
  );

  // Toasts
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const pushToast = useCallback(
    (title: string, description?: string, tone: ToastItem["tone"] = "info") => {
      const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
      setToasts((prev) => [...prev.slice(-3), { id, title, description, tone }]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((item) => item.id !== id));
      }, 4800);
    },
    [],
  );

  const dismissToast = useCallback((id: string) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const refreshUserLibraryState = useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [snap, allMangas] = await Promise.all([
        api.libraryGetState(),
        api.libraryListAllManga().catch(() => [] as LibraryEntry[]),
      ]);
      setCustomLists(snap.customLists);
      setLibrarySettings(snap.settings);
      setLibraryStats(snap.stats);
      setCloudAccounts(snap.cloudAccounts);
      setMangaLibLookup(buildMangaLibraryLookup(allMangas));
    } catch {
      // non-blocking
    }
  }, []);

  const handleUpdateLibrarySettings = useCallback(
    async (next: LibrarySettings) => {
      setLibrarySettings(next);
      try {
        const saved = await api.libraryUpdateSettings(next);
        setLibrarySettings(saved);
      } catch {
        // non-blocking
      }
    },
    [],
  );

  const handleCreateCustomList = useCallback(
    async (name: string): Promise<CustomList | null> => {
      try {
        const created = await api.libraryCreateList(name);
        await refreshUserLibraryState();
        return created;
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
        return null;
      }
    },
    [refreshUserLibraryState, pushToast, t.errorTitle],
  );

  const loadMangaCatalog = useCallback(
    async (forceRefresh = false, targetPage?: number) => {
      const effectiveSearch =
        section === "manga" && debouncedSearch.length >= 2
          ? debouncedSearch
          : "";
      const effPage = targetPage ?? mangaPage;
      const cacheKey = `${mangaFeed}|${mangaGenre}|${mangaStatus}|${effectiveSearch}|${effPage}|${lang}`;
      if (!forceRefresh) {
        const cached = mangaCatalogCache.current.get(cacheKey);
        if (cached && cached.items.length > 0) {
          setMangaTitle(cached.title);
          setMangaSubtitle(cached.subtitle);
          setMangaItems(cached.items);
          setMangaHasNextPage(cached.hasNextPage);
          if (cached.heroItems.length > 0 && effectiveSearch.length === 0) {
            setMangaHeroItems(cached.heroItems);
          }
          setMangaError(null);
          setLoadingManga(false);
          return;
        }
      }
      const seq = ++mangaFetchSeq.current;
      setLoadingManga(true);
      setMangaError(null);
      try {
        const res = await api.getMangaCatalog({
          feed: mangaFeed,
          search: effectiveSearch || undefined,
          genre: mangaGenre !== "Todos" ? mangaGenre : undefined,
          status: mangaStatus !== "ALL" ? mangaStatus : undefined,
          page: effPage,
          lang,
        });
        if (seq !== mangaFetchSeq.current) return;
        if (res.items.length > 0) {
          mangaCatalogCache.current.set(cacheKey, res);
        }
        setMangaTitle(res.title);
        setMangaSubtitle(res.subtitle);
        setMangaItems(res.items);
        setMangaHasNextPage(res.hasNextPage);
        if (res.heroItems.length > 0 && effectiveSearch.length === 0) {
          setMangaHeroItems(res.heroItems);
        }
      } catch (err) {
        if (seq !== mangaFetchSeq.current) return;
        setMangaError(String(err));
      } finally {
        if (seq === mangaFetchSeq.current) setLoadingManga(false);
      }
    },
    [section, debouncedSearch, mangaFeed, mangaGenre, mangaStatus, mangaPage, lang],
  );

  const openMangaHub = useCallback(
    async (item: MangaMediaItem) => {
      setPreviewManga(item);
      setMangaHub(null);
      setMangaHubError(null);
      setLoadingMangaHub(true);

      // Immediate match from full local index (all 800+ saved mangas, by ID/slug/aliases!)
      const instantLocal = findTrackedManga(item, mangaLibLookup) ?? null;
      setActiveMangaLibEntry(instantLocal);
      void api
        .libraryFindMangaEntry({
          title: item.title,
          titleAlt: item.titleEnglish ?? item.titleNative ?? null,
          anilistId: item.anilistId,
          malId: item.malId,
          sourceUrl: item.sourceUrl,
        })
        .then((found) => {
          if (found) setActiveMangaLibEntry(found);
        })
        .catch(() => {});

      const seq = ++mangaHubSeq.current;
      try {
        const detail = await api.getMangaHub({
          anilistId: item.anilistId,
          titleQuery: item.title,
          sourceHint: item.sourceHint,
          sourceUrl: item.sourceUrl,
          fallbackCover: item.coverUrl,
          lang,
        });
        if (seq !== mangaHubSeq.current) return;
        setMangaHub(detail);

        // Re-check library using ALL discovered synonyms/IDs/URLs so alternate mgeko titles match Mihon entries!
        void api
          .libraryFindMangaEntry({
            title: detail.media.title,
            titleAlt: detail.media.titleEnglish ?? item.title,
            anilistId: detail.media.anilistId ?? item.anilistId,
            malId: detail.media.malId ?? item.malId,
            sourceUrl: detail.sources[0]?.mangaUrl ?? item.sourceUrl,
            aliases: [item.title, ...detail.synonyms],
          })
          .then((matched) => {
            if (seq === mangaHubSeq.current && matched) {
              setActiveMangaLibEntry(matched);
            }
          })
          .catch(() => {});

        // If Screen 2 upgraded a scanlator thumbnail to an official HD cover, propagate it back to Screen 1!
        if (
          detail.media.coverUrl &&
          detail.media.coverUrl !== item.coverUrl &&
          isOfficialHdCoverUrl(detail.media.coverUrl)
        ) {
          setMangaItems((prev) =>
            prev.map((m) =>
              m.id === item.id ||
              normalizeMangaLookup(m.title) === normalizeMangaLookup(item.title)
                ? { ...m, coverUrl: detail.media.coverUrl }
                : m,
            ),
          );
        }
      } catch (err) {
        if (seq !== mangaHubSeq.current) return;
        setMangaHubError(String(err));
      } finally {
        if (seq === mangaHubSeq.current) setLoadingMangaHub(false);
      }
    },
    [lang, mangaLibLookup],
  );

  useEffect(() => {
    void refreshUserLibraryState();
  }, [refreshUserLibraryState]);

  useEffect(() => {
    if (section === "manga") {
      void loadMangaCatalog(false);
    }
  }, [section, loadMangaCatalog]);

  useEffect(() => {
    if (!previewAnime) {
      setActiveAnimeLibEntry(null);
      return;
    }
    void api
      .libraryGetEntry(`anime:${previewAnime.anilistId}`)
      .then(setActiveAnimeLibEntry)
      .catch(() => setActiveAnimeLibEntry(null));
  }, [previewAnime]);

  useEffect(() => {
    const active = cinemaMeta?.media ?? previewCinema;
    if (!active) {
      setActiveCinemaLibEntry(null);
      return;
    }
    const prefix = active.mediaType === "series" ? "series" : "movie";
    void api
      .libraryGetEntry(`${prefix}:${active.imdbId}`)
      .then(setActiveCinemaLibEntry)
      .catch(() => setActiveCinemaLibEntry(null));
  }, [previewCinema, cinemaMeta]);

  const refreshLibraryFolders = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setScanningLibrary(true);
    try {
      const [items, seriesList] = await Promise.all([
        api.scanAnimeLibrary().catch(() => [] as LocalLibraryFolderItem[]),
        api.listTrackedSeriesFolders().catch(() => [] as SeriesFolderStatus[]),
      ]);
      setLibraryFolders(items);
      setTrackedSeries(seriesList);
    } catch {
      // Non-blocking
    } finally {
      setScanningLibrary(false);
    }
  }, []);

  // Debounce search input
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedSearch(searchInput.trim());
    }, 260);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  // Initial language, wallpapers, P2P & folder scan
  useEffect(() => {
    void api
      .getAppLanguage()
      .then((savedLang) => setLang(savedLang))
      .catch(() => {});

    void api
      .getPanoramicWallpapers()
      .then((items) => {
        if (items.length > 0) {
          setWallpapers((prev) => {
            const seen = new Set<string>();
            const out: WallpaperItem[] = [];
            for (const w of [...items, ...prev]) {
              if (!w.imageUrl || seen.has(w.imageUrl)) continue;
              seen.add(w.imageUrl);
              out.push(w);
            }
            return out;
          });
        }
      })
      .catch(() => {});

    void api
      .p2pGetSnapshot()
      .then((snap) => setP2pSnapshot(snap))
      .catch(() => {});

    void api
      .getMediaDownloadDirs()
      .then(setMediaDirs)
      .catch(() => {});

    void api
      .mangaCbzGetJobs()
      .then((jobs) => {
        if (!seenCompletedCbzRef.current) {
          seenCompletedCbzRef.current = new Set(
            jobs.filter((j) => j.state === "completed").map((j) => j.jobId),
          );
        }
        setCbzJobs(jobs);
      })
      .catch(() => {});

    void api
      .mangaScanOfflineLibrary()
      .then(setOfflineMangas)
      .catch(() => {});

    const unlisteners: Array<() => void> = [];

    void api
      .onShortlinkProgress((payload) => {
        setProgressMap((prev) => ({
          ...prev,
          [payload.canonicalKey]: payload,
        }));
      })
      .then((fn) => unlisteners.push(fn));

    void api
      .onShortlinkResolved((payload) => {
        setProgressMap((prev) => {
          const next = { ...prev };
          delete next[payload.canonicalKey];
          return next;
        });
        setAnimeHub((prev) => {
          if (!prev) return prev;
          let changed = false;
          const darkmahouEpisodes = prev.darkmahouEpisodes.map((ep) => {
            const links = ep.links.map((l) => {
              if (
                l.linkId === payload.linkId ||
                canonicalShortlinkKey(l.url) === payload.canonicalKey
              ) {
                changed = true;
                return { ...l, savedMagnet: payload.magnetUri };
              }
              return l;
            });
            return { ...ep, links };
          });
          return changed ? { ...prev, darkmahouEpisodes } : prev;
        });
      })
      .then((fn) => unlisteners.push(fn));

    // 1 som + 1 toast por lote de conclusões (nunca um por item).
    const announceCompletions = (
      titles: { pt: [string, string]; en: [string, string] },
      lines: string[],
    ) => {
      if (lines.length === 0) return;
      const notif = studioSettingsRef.current.notifications;
      if (notif.soundEnabled) {
        void playDownloadNotificationSound({
          preset: notif.soundPreset,
          customAudioPath: notif.customAudioPath,
          volumePct: notif.volume,
        });
      }
      if (notif.visualEnabled) {
        const [one, many] = langRef.current === "pt-BR" ? titles.pt : titles.en;
        const shown = lines.slice(0, 3).join(" · ");
        const extra = lines.length > 3 ? ` +${lines.length - 3}` : "";
        pushToast(
          lines.length === 1 ? one : many.replace("{n}", String(lines.length)),
          shown + extra,
          "success",
        );
      }
    };

    void api
      .onP2pTick((snap) => setP2pSnapshot(snap))
      .then((fn) => unlisteners.push(fn));

    // Hub aberto pelo núcleo recebe torrents/nota/DarkMahou/sinopse PT quando chegam.
    void api
      .onAnimeHubSources(({ hub }) =>
        setAnimeHub((prev) =>
          prev && prev.media.anilistId === hub.media.anilistId ? hub : prev,
        ),
      )
      .then((fn) => unlisteners.push(fn));

    void api
      .onP2pDownloadCompleted(({ items }) =>
        announceCompletions(
          {
            pt: ["Download concluído!", "{n} downloads concluídos!"],
            en: ["Download completed!", "{n} downloads completed!"],
          },
          items.map((i) => `${i.animeTitle}${i.episodeLabel ? ` · ${i.episodeLabel}` : ""}`),
        ),
      )
      .then((fn) => unlisteners.push(fn));

    void api
      .listenMangaCbzDownloads((jobs) => {
        setCbzJobs(jobs);
        const seen = seenCompletedCbzRef.current;
        if (!seen) {
          seenCompletedCbzRef.current = new Set(
            jobs.filter((j) => j.state === "completed").map((j) => j.jobId),
          );
        } else {
          const fresh = jobs.filter((j) => j.state === "completed" && !seen.has(j.jobId));
          fresh.forEach((j) => seen.add(j.jobId));
          announceCompletions(
            {
              pt: ["Download CBZ concluído!", "{n} downloads CBZ concluídos!"],
              en: ["CBZ download completed!", "{n} CBZ downloads completed!"],
            },
            fresh.map((j) => `${j.mangaTitle} (${j.completedChapters} CBZ)`),
          );
        }
        if (jobs.some((j) => j.state === "completed")) {
          void api
            .mangaScanOfflineLibrary()
            .then(setOfflineMangas)
            .catch(() => {});
        }
      })
      .then((fn) => unlisteners.push(fn));

    void api
      .listenMobileSyncUpdated((payload) => {
        void refreshUserLibraryState();
        const isPt = langRef.current === "pt-BR";
        pushToast(
          isPt
            ? `Sincronizado com ${payload.deviceName}!`
            : `Synced with ${payload.deviceName}!`,
          isPt
            ? `${payload.added} novos · ${payload.updated} atualizados`
            : `${payload.added} added · ${payload.updated} updated`,
          "success",
        );
      })
      .then((fn) => unlisteners.push(fn));

    return () => {
      for (const un of unlisteners) un();
    };
  }, [refreshLibraryFolders, refreshUserLibraryState, pushToast]);

  useEffect(() => {
    if (section === "downloads" || section === "manga") {
      if (section === "downloads") void refreshLibraryFolders();
      void api
        .mangaScanOfflineLibrary()
        .then(setOfflineMangas)
        .catch(() => {});
    }
  }, [section, refreshLibraryFolders]);

  const handleChangeLang = useCallback((next: AppLanguage) => {
    setLang(next);
    setCinemaPage(1);
    void api.setAppLanguage(next);
  }, []);

  // Load Unified Catalog whenever filters, search, or language change
  const loadCatalog = useCallback(
    async (targetPage: number, append: boolean, forceRefresh = false) => {
      const effectiveSearch =
        debouncedSearch.length >= 2 ? debouncedSearch : "";
      const cacheKey = `${feed}|${genre}|${customSeason}|${customYear}|${effectiveSearch}|${targetPage}|${lang}`;

      if (!append && !forceRefresh) {
        const cached = animeCatalogCache.current.get(cacheKey);
        if (cached && cached.items.length > 0) {
          setCatalogTitle(cached.titlePt);
          setCatalogSubtitle(cached.subtitlePt);
          setHasNextPage(cached.hasNextPage);
          setPage(targetPage);
          setCatalogItems(cached.items);
          if (
            targetPage === 1 &&
            cached.heroItems.length > 0 &&
            effectiveSearch.length === 0
          ) {
            setHeroItems(cached.heroItems);
          }
          setCatalogError(null);
          setLoadingCatalog(false);
          return;
        }
      }

      const seq = ++fetchSeq.current;
      if (append) {
        setLoadingMore(true);
      } else {
        setLoadingCatalog(true);
        setCatalogError(null);
      }

      try {
        const res = await api.getUnifiedCatalog({
          feed,
          search: effectiveSearch || undefined,
          genre: genre !== "Todos" ? genre : undefined,
          customSeason: feed === "custom_season" ? customSeason : undefined,
          customYear: feed === "custom_season" ? customYear : undefined,
          page: targetPage,
          lang,
        });
        if (seq !== fetchSeq.current) return;

        if (!append && res.items.length > 0) {
          animeCatalogCache.current.set(cacheKey, res);
        }

        setCatalogTitle(res.titlePt);
        setCatalogSubtitle(res.subtitlePt);
        setHasNextPage(res.hasNextPage);
        setPage(targetPage);

        if (append) {
          setCatalogItems((prev) => {
            const seen = new Set(prev.map((p) => p.anilistId));
            return [
              ...prev,
              ...res.items.filter((item) => !seen.has(item.anilistId)),
            ];
          });
        } else {
          setCatalogItems(res.items);
          if (res.heroItems.length > 0 && effectiveSearch.length === 0) {
            setHeroItems(res.heroItems);
          }
        }
      } catch (err) {
        if (seq !== fetchSeq.current) return;
        setCatalogError(String(err));
      } finally {
        if (seq === fetchSeq.current) {
          setLoadingCatalog(false);
          setLoadingMore(false);
        }
      }
    },
    [feed, debouncedSearch, genre, customSeason, customYear, lang],
  );

  useEffect(() => {
    void loadCatalog(1, false);
  }, [loadCatalog]);

  // Load HD Cinema Wallpapers & IMDb Catalog
  useEffect(() => {
    void api
      .getCinemaWallpapers(lang)
      .then((items) => {
        if (items.length > 0) {
          setCinemaWallpapers((prev) => {
            const seen = new Set<string>();
            const out: WallpaperItem[] = [];
            for (const w of [...items, ...prev]) {
              if (!w.imageUrl || seen.has(w.imageUrl)) continue;
              seen.add(w.imageUrl);
              out.push(w);
            }
            return out;
          });
        }
      })
      .catch(() => {});
  }, [lang]);

  const loadCinemaCatalog = useCallback(
    async (forceRefresh = false, targetPage?: number) => {
      const effectiveSearch =
        section === "cinema" && debouncedSearch.length >= 2
          ? debouncedSearch
          : "";
      const effPage = targetPage ?? cinemaPage;
      const cacheKey = `${cinemaFeed}|${cinemaGenre}|${effectiveSearch}|${effPage}|${lang}`;

      if (!forceRefresh) {
        const cached = cinemaCatalogCache.current.get(cacheKey);
        if (cached && cached.items.length > 0) {
          setCinemaTitle(cached.title);
          setCinemaSubtitle(cached.subtitle);
          setCinemaItems(cached.items);
          setCinemaHasNextPage(Boolean(cached.hasNextPage));
          if (cached.heroItems.length > 0 && effectiveSearch.length === 0) {
            setCinemaHeroItems(cached.heroItems);
          }
          setCinemaError(null);
          setLoadingCinema(false);
          return;
        }
      }

      const seq = ++cinemaFetchSeq.current;
      setLoadingCinema(true);
      setCinemaError(null);
      try {
        const res = await api.getCinemaCatalog({
          feed: cinemaFeed,
          search: effectiveSearch || undefined,
          genre: cinemaGenre !== "Todos" ? cinemaGenre : undefined,
          page: effPage,
          lang,
        });
        if (seq !== cinemaFetchSeq.current) return;
        if (res.items.length > 0) {
          cinemaCatalogCache.current.set(cacheKey, res);
        }
        setCinemaTitle(res.title);
        setCinemaSubtitle(res.subtitle);
        setCinemaItems(res.items);
        setCinemaHasNextPage(Boolean(res.hasNextPage));
        if (res.heroItems.length > 0 && effectiveSearch.length === 0) {
          setCinemaHeroItems(res.heroItems);
        }
      } catch (err) {
        if (seq !== cinemaFetchSeq.current) return;
        setCinemaError(String(err));
      } finally {
        if (seq === cinemaFetchSeq.current) {
          setLoadingCinema(false);
        }
      }
    },
    [cinemaFeed, cinemaGenre, cinemaPage, debouncedSearch, lang, section],
  );

  useEffect(() => {
    setCinemaPage(1);
  }, [cinemaFeed, cinemaGenre, debouncedSearch, lang]);

  useEffect(() => {
    if (section === "cinema") {
      void loadCinemaCatalog(false);
    }
  }, [section, loadCinemaCatalog]);

  useEffect(() => {
    if (!isTauriRuntime() || cinemaItems.length === 0) return;
    const batch = cinemaItems
      .slice(0, 12)
      .filter((c) => {
        const key = `${c.imdbId}:${c.uploadSeason ?? 1}:${lang}`;
        if (prefetchedCinemaKeys.current.has(key)) return false;
        prefetchedCinemaKeys.current.add(key);
        return true;
      })
      .map((c) => ({
        imdbId: c.imdbId,
        mediaType: c.mediaType,
        titlePt: c.titlePt,
        titleOriginal: c.titleOriginal,
        year: c.year,
        posterUrl: c.posterUrl,
        sourceSite: c.sourceSite ?? null,
        sourcePageUrl: c.sourcePageUrl ?? null,
        uploadSeason: c.uploadSeason ?? null,
      }));
    if (batch.length > 0) {
      void api.prefetchCinemaItems(batch, lang);
    }
  }, [cinemaItems, lang]);

  const handleHoverCinema = useCallback(
    (item: CinemaMediaItem) => {
      if (!isTauriRuntime()) return;
      const key = `${item.imdbId}:${item.uploadSeason ?? 1}:${lang}`;
      if (prefetchedCinemaKeys.current.has(key)) return;
      prefetchedCinemaKeys.current.add(key);
      void api.prefetchCinemaItems(
        [
          {
            imdbId: item.imdbId,
            mediaType: item.mediaType,
            titlePt: item.titlePt,
            titleOriginal: item.titleOriginal,
            year: item.year,
            posterUrl: item.posterUrl,
            sourceSite: item.sourceSite ?? null,
            sourcePageUrl: item.sourcePageUrl ?? null,
            uploadSeason: item.uploadSeason ?? null,
          },
        ],
        lang,
      );
    },
    [lang],
  );

  const refreshActiveSeriesFolderStatus = useCallback(
    async (
      media: CinemaMediaItem,
      metaDetail: CinemaMetaDetail | null,
      season: number,
    ) => {
      if (!isTauriRuntime() || media.mediaType !== "series") {
        setSeriesFolderStatus(null);
        return;
      }
      const todayIso = new Date(Date.now() - 3 * 3600 * 1000)
        .toISOString()
        .slice(0, 10);
      const airedEps = (metaDetail?.episodes ?? [])
        .filter(
          (ep) =>
            ep.season === season && (!ep.released || ep.released <= todayIso),
        )
        .map((ep) => ep.episode);
      try {
        const st = await api.getSeriesFolderStatus({
          imdbId: media.imdbId,
          titlePt: media.titlePt,
          titleOriginal: media.titleOriginal,
          posterUrl: media.posterUrl,
          season,
          airedEpisodes: airedEps,
          nextEpisodeLabelPt: metaDetail?.nextEpisodeLabelPt ?? null,
          nextEpisodeLabelEn: metaDetail?.nextEpisodeLabelEn ?? null,
        });
        setSeriesFolderStatus(st);
      } catch {
        setSeriesFolderStatus(null);
      }
    },
    [],
  );

  const loadCinemaTorrents = useCallback(
    async (
      media: CinemaMediaItem,
      season: number,
      episode: number | null,
      forceRefresh = false,
    ) => {
      const tKey = `${media.imdbId}|${media.mediaType}|${media.mediaType === "series" ? season : 0}|${episode ?? "all"}|${lang}`;
      if (!forceRefresh) {
        const cached = cinemaTorrentsCache.current.get(tKey);
        if (cached) {
          setCinemaTorrents(cached);
          setCinemaTorrentsError(null);
          setLoadingCinemaTorrents(false);
          return;
        }
      }

      const seq = ++cinemaTorrentSeq.current;
      setLoadingCinemaTorrents(true);
      setCinemaTorrentsError(null);
      try {
        const summary = await api.getCinemaTorrents({
          imdbId: media.imdbId,
          mediaType: media.mediaType,
          titlePt: media.titlePt,
          titleOriginal: media.titleOriginal,
          year: media.year,
          season: media.mediaType === "series" ? season : null,
          episode: media.mediaType === "series" ? episode : null,
          sourceSite: media.sourceSite ?? null,
          sourcePageUrl: media.sourcePageUrl ?? null,
          lang,
        });
        if (seq !== cinemaTorrentSeq.current) return;
        cinemaTorrentsCache.current.set(tKey, summary);
        setCinemaTorrents(summary);
      } catch (err) {
        if (seq !== cinemaTorrentSeq.current) return;
        setCinemaTorrentsError(String(err));
      } finally {
        if (seq === cinemaTorrentSeq.current) {
          setLoadingCinemaTorrents(false);
        }
      }
    },
    [lang],
  );

  const openCinemaHub = useCallback(
    async (
      item: CinemaMediaItem,
      season?: number,
      episode: number | null = null,
      forceRefresh = false,
    ) => {
      const effectiveSeason = season ?? item.uploadSeason ?? 1;
      const metaSeq = ++cinemaMetaSeq.current;
      setPreviewCinema(item);
      setCinemaSeason(effectiveSeason);
      setCinemaEpisode(episode);
      setCinemaMetaError(null);
      setCinemaTorrents(null);
      setCinemaTorrentsError(null);
      setSeriesFolderStatus(null);

      // For real IMDb items with year, run meta + torrents in parallel at t=0ms.
      // For recent torrent upload cards (`upload:...`), resolve meta first (~0.8s)
      // so the direct page's IMDb ID + cached direct magnets flow straight into torrents!
      const isDirectUpload = !item.imdbId.startsWith("tt");
      const startedTorrentsEarly = !isDirectUpload && Boolean(item.year);
      if (startedTorrentsEarly) {
        void loadCinemaTorrents(item, effectiveSeason, episode, forceRefresh);
      } else {
        setLoadingCinemaTorrents(true);
      }

      const metaKey = `${item.imdbId}|${item.mediaType}|${lang}`;
      if (!forceRefresh) {
        const cachedMeta = cinemaMetaCache.current.get(metaKey);
        if (cachedMeta) {
          setCinemaMeta(cachedMeta);
          setLoadingCinemaMeta(false);
          void refreshActiveSeriesFolderStatus(
            cachedMeta.media,
            cachedMeta,
            effectiveSeason,
          );
          if (!startedTorrentsEarly) {
            void loadCinemaTorrents(
              cachedMeta.media,
              effectiveSeason,
              episode,
              false,
            );
          }
          return;
        }
      }

      setCinemaMeta(null);
      setLoadingCinemaMeta(true);
      try {
        const fetched = await api.getCinemaMeta({
          imdbId: item.imdbId,
          mediaType: item.mediaType,
          lang,
          fallbackTitle: item.titlePt,
          fallbackYear: item.year,
          fallbackPoster: item.posterUrl,
          sourceSite: item.sourceSite ?? null,
          sourcePageUrl: item.sourcePageUrl ?? null,
          uploadSeason: item.uploadSeason ?? null,
        });
        if (metaSeq !== cinemaMetaSeq.current) return;
        cinemaMetaCache.current.set(metaKey, fetched);
        setCinemaMeta(fetched);
        if (
          fetched.media.posterUrl &&
          fetched.media.posterUrl !== item.posterUrl &&
          fetched.media.posterUrl.includes("m.media-amazon.com")
        ) {
          setCinemaItems((prev) =>
            prev.map((c) =>
              c.imdbId === item.imdbId
                ? { ...c, posterUrl: fetched.media.posterUrl }
                : c,
            ),
          );
        }
        void refreshActiveSeriesFolderStatus(
          fetched.media,
          fetched,
          effectiveSeason,
        );
        if (!startedTorrentsEarly) {
          void loadCinemaTorrents(
            fetched.media,
            effectiveSeason,
            episode,
            forceRefresh,
          );
        }
      } catch (err) {
        if (metaSeq !== cinemaMetaSeq.current) return;
        setCinemaMetaError(String(err));
        if (!startedTorrentsEarly) {
          void loadCinemaTorrents(item, effectiveSeason, episode, forceRefresh);
        }
      } finally {
        if (metaSeq === cinemaMetaSeq.current) {
          setLoadingCinemaMeta(false);
        }
      }
    },
    [lang, loadCinemaTorrents, refreshActiveSeriesFolderStatus],
  );

  const handleDownloadSeriesSeason = useCallback(
    async (
      media: CinemaMediaItem,
      season: number,
      airedEpisodes: number[],
      autoSubtitlePtbr: boolean,
    ) => {
      if (!isTauriRuntime()) return;
      setSeriesBatchDownloading(true);
      try {
        const res = await api.downloadMissingSeriesEpisodes({
          imdbId: media.imdbId,
          titlePt: media.titlePt,
          titleOriginal: media.titleOriginal,
          year: media.year,
          posterUrl: media.posterUrl,
          season,
          airedEpisodes: airedEpisodes.length > 0 ? airedEpisodes : null,
          autoSubtitlePtbr,
          lang,
        });
        if (res.queuedCount === 0 && res.skippedExistingCount > 0) {
          pushToast(
            lang === "en"
              ? `Season ${season} folder is already up to date!`
              : `Pasta da ${season}ª Temporada já está em dia!`,
            `${res.skippedExistingCount} EP · ${res.targetFolder}`,
            "info",
          );
        } else if (res.queuedCount > 0) {
          const subNote =
            res.subtitlesDownloaded > 0
              ? lang === "en"
                ? ` · ${res.subtitlesDownloaded} EN .srt saved`
                : ` · ${res.subtitlesDownloaded} legenda(s) .srt`
              : "";
          pushToast(
            lang === "en"
              ? `${res.queuedCount} item(s) queued for Season ${season}${subNote}`
              : `${res.queuedCount} download(s) na fila da ${season}ª Temporada${subNote}`,
            res.targetFolder,
            "success",
          );
          setPreviewCinema(null);
          setSection("downloads");
        } else {
          pushToast(
            lang === "en"
              ? "No verified torrent found for this season"
              : "Nenhum torrent verificado encontrado para esta temporada",
            lang === "en" ? media.titleOriginal : media.titlePt,
            "info",
          );
        }
        void refreshActiveSeriesFolderStatus(media, cinemaMeta, season);
        void refreshLibraryFolders();
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      } finally {
        setSeriesBatchDownloading(false);
      }
    },
    [
      cinemaMeta,
      lang,
      pushToast,
      refreshActiveSeriesFolderStatus,
      refreshLibraryFolders,
      t.errorTitle,
    ],
  );

  const handleToggleSeriesAutoSync = useCallback(
    async (
      media: CinemaMediaItem,
      season: number,
      autoSubtitlePtbr: boolean,
      enabled: boolean,
    ) => {
      if (!isTauriRuntime()) return;
      try {
        await api.setSeriesAutoSync({
          imdbId: media.imdbId,
          title: media.titlePt,
          titleOriginal: media.titleOriginal,
          posterUrl: media.posterUrl,
          season,
          autoSubtitlePtbr,
          enabled,
        });
        pushToast(
          enabled
            ? lang === "en"
              ? "Series Auto-Download enabled"
              : "Acompanhamento Automático ativado"
            : lang === "en"
              ? "Series Auto-Download disabled"
              : "Acompanhamento Automático desativado",
          enabled
            ? lang === "en"
              ? `Folder created & watching Season ${season} for new episodes.`
              : `Pasta criada e acompanhando novos episódios da ${season}ª Temporada.`
            : media.titlePt,
          "success",
        );
        void refreshActiveSeriesFolderStatus(media, cinemaMeta, season);
        void refreshLibraryFolders();
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      }
    },
    [
      cinemaMeta,
      lang,
      pushToast,
      refreshActiveSeriesFolderStatus,
      refreshLibraryFolders,
      t.errorTitle,
    ],
  );

  const handleDownloadCinemaTorrent = useCallback(
    async (
      item: CinemaTorrentItem,
      media: CinemaMediaItem,
      autoSubtitlePtbr: boolean,
      season: number | null,
      episode: number | null,
    ) => {
      if (!isTauriRuntime()) return;
      try {
        const res = await api.cinemaDownloadTorrent({
          magnetUri: item.magnetUri,
          imdbId: media.imdbId,
          mediaType: media.mediaType,
          title: lang === "en" ? media.titleOriginal : media.titlePt,
          releaseTitle: item.title,
          qualityLabel: item.qualityLabel,
          season,
          episode,
          coverUrl: media.posterUrl,
          autoSubtitlePtbr,
          lang,
        });

        const subMsg = res.subtitle
          ? lang === "en"
            ? ` · English subtitle saved: ${res.subtitle.fileName}`
            : ` · Legenda PT-BR salva: ${res.subtitle.fileName}`
          : "";

        pushToast(
          res.download.state === "queued"
            ? lang === "en"
              ? `Queued (#${res.download.queuePosition ?? 1})`
              : `Na fila sequencial (#${res.download.queuePosition ?? 1})`
            : lang === "en"
              ? "Downloading now"
              : "Baixando agora",
          `${lang === "en" ? media.titleOriginal : media.titlePt} (${item.qualityLabel})${subMsg}`,
          "success",
        );
      } catch (err) {
        pushToast(
          lang === "en" ? "Download failed" : "Falha ao baixar",
          String(err),
          "error",
        );
      }
    },
    [lang, pushToast],
  );

  const handleDownloadCinemaSubtitleOnly = useCallback(
    async (
      media: CinemaMediaItem,
      season: number | null,
      episode: number | null,
    ) => {
      if (!isTauriRuntime()) return;
      try {
        const sub = await api.cinemaDownloadSubtitleOnly({
          imdbId: media.imdbId,
          mediaType: media.mediaType,
          title: lang === "en" ? media.titleOriginal : media.titlePt,
          season,
          episode,
          lang,
        });
        if (sub) {
          pushToast(
            lang === "en"
              ? "English Subtitle (.srt) Saved"
              : "Legenda PT-BR (.srt) Salva",
            sub.savedPath,
            "success",
          );
        } else {
          pushToast(
            lang === "en"
              ? "No English subtitle found"
              : "Legenda PT-BR não localizada",
            lang === "en" ? media.titleOriginal : media.titlePt,
            "info",
          );
        }
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      }
    },
    [lang, pushToast, t.errorTitle],
  );

  const mergedWallpapers = useMemo(() => {
    const out: WallpaperItem[] = [];
    const seen = new Set<string>();
    for (const w of wallpapers) {
      if (!w.imageUrl || seen.has(w.imageUrl)) continue;
      seen.add(w.imageUrl);
      out.push(w);
    }
    return out;
  }, [wallpapers]);

  const mergedCinemaWallpapers = useMemo(() => {
    const out: WallpaperItem[] = [];
    const seen = new Set<string>();
    for (const w of cinemaWallpapers) {
      if (!w.imageUrl || seen.has(w.imageUrl)) continue;
      seen.add(w.imageUrl);
      out.push(w);
    }
    return out;
  }, [cinemaWallpapers]);

  const isCinemaMode = section === "cinema";
  const activeWallpaperPool = isCinemaMode
    ? mergedCinemaWallpapers
    : mergedWallpapers;
  const activeWallpaperIdx = isCinemaMode ? cinemaWallpaperIdx : wallpaperIdx;
  const setActiveWallpaperIdx = isCinemaMode
    ? setCinemaWallpaperIdx
    : setWallpaperIdx;

  const currentWallpaper =
    activeWallpaperPool.length > 0
      ? activeWallpaperPool[activeWallpaperIdx % activeWallpaperPool.length]
      : null;

  const openAnimeHub = useCallback(
    async (item: CatalogMediaItem) => {
      setPreviewAnime(item);
      setAnimeHub(null);
      setHubError(null);
      setLoadingHub(true);

      try {
        const hub = await api.getUnifiedAnimeHub({
          anilistId: item.anilistId > 0 ? item.anilistId : null,
          malId: item.malId,
          titleQuery: item.titleRomaji || item.displayTitle,
          lang,
        });
        setAnimeHub(hub);
        if (
          hub.media.coverUrl &&
          hub.media.coverUrl !== item.coverUrl &&
          hub.media.coverUrl.includes("s4.anilist.co")
        ) {
          setCatalogItems((prev) =>
            prev.map((a) =>
              a.anilistId === item.anilistId
                ? { ...a, coverUrl: hub.media.coverUrl }
                : a,
            ),
          );
        }
      } catch (err) {
        setHubError(String(err));
      } finally {
        setLoadingHub(false);
      }
    },
    [lang],
  );

  const handleOpenWallpaperItem = useCallback(
    (wp: WallpaperItem) => {
      if (wp.id.startsWith("tt")) {
        void openCinemaHub({
          imdbId: wp.id,
          imdbUrl:
            lang === "en"
              ? `https://www.imdb.com/title/${wp.id}/`
              : `https://www.imdb.com/pt/title/${wp.id}/`,
          mediaType: wp.matchedSlug === "series" ? "series" : "movie",
          titlePt: wp.title,
          titleOriginal: wp.subtitle || wp.title,
          year: null,
          runtime: null,
          imdbRating: wp.score,
          voteCount: null,
          metascore: null,
          posterUrl: wp.coverUrl,
          backdropUrl: wp.imageUrl,
          logoUrl: null,
          synopsis: null,
          genres: [],
          director: null,
          trailerUrl: null,
        });
        return;
      }
      const numericId = Number(wp.id) || 0;
      void openAnimeHub({
        anilistId: numericId,
        malId: wp.malId,
        malUrl: wp.malId ? `https://myanimelist.net/anime/${wp.malId}` : null,
        titleRomaji: wp.title,
        titleEnglish: wp.subtitle,
        titleNative: null,
        displayTitle: wp.title,
        coverUrl: wp.coverUrl,
        bannerUrl: wp.imageUrl,
        synopsis: null,
        score: wp.score,
        popularity: null,
        statusPt: "Destaque",
        rawStatus: "UNKNOWN",
        formatPt: "Série TV",
        seasonLabelPt: null,
        season: null,
        seasonYear: null,
        totalEpisodes: null,
        nextEpisode: null,
        nextAiringAt: null,
        weekdayPt: null,
        airingTimeBrt: null,
        studio: null,
        genresPt: [],
        trailerUrl: null,
      });
    },
    [lang, openAnimeHub, openCinemaHub],
  );

  // 1-Click Episode -> Sequential Queue (1 download at a time)
  const handleDownloadDarkMahouEpisode = useCallback(
    async (
      link: DownloadFormatLink,
      episodeTitle: string,
      episodeNumber: number | null,
      animeTitle: string,
      coverUrl: string,
      exactTargetFolder: string | null = null,
    ) => {
      if (!isTauriRuntime()) return;

      setOpeningLinkIds((prev) => new Set(prev).add(link.linkId));
      try {
        let magnet = link.savedMagnet;
        if (!magnet) {
          if (link.isMagnet) {
            magnet = link.url;
          } else {
            const bypassed = await api.resolveEpisodeLink(
              link.url,
              link.linkId,
              false,
            );
            magnet = bypassed.magnetUri;
          }
        }

        const item = await api.p2pAddDownload({
          magnetOrUrl: magnet,
          animeTitle,
          episodeLabel: episodeTitle,
          episodeNumber,
          coverUrl,
          exactTargetFolder,
        });

        pushToast(
          item.state === "queued"
            ? lang === "pt-BR"
              ? `Adicionado na fila (#${item.queuePosition ?? 1})`
              : `Added to queue (#${item.queuePosition ?? 1})`
            : lang === "pt-BR"
              ? "Baixando agora"
              : "Downloading now",
          `${animeTitle} · ${episodeTitle}`,
          "success",
        );
      } catch (err) {
        pushToast(
          lang === "pt-BR"
            ? "Não foi possível iniciar o episódio"
            : "Failed to start episode",
          String(err),
          "error",
        );
      } finally {
        setOpeningLinkIds((prev) => {
          const next = new Set(prev);
          next.delete(link.linkId);
          return next;
        });
      }
    },
    [lang, pushToast],
  );

  const handleDownloadNyaaTorrent = useCallback(
    async (
      item: ExternalTorrentItem,
      animeTitle: string,
      coverUrl: string,
      exactTargetFolder: string | null = null,
    ) => {
      if (!isTauriRuntime()) return;
      try {
        const added = await api.p2pAddDownload({
          magnetOrUrl: item.magnetUri,
          animeTitle,
          episodeLabel: item.isBatch
            ? item.rangeStart && item.rangeEnd
              ? lang === "en"
                ? `Episodes ${item.rangeStart}–${item.rangeEnd}`
                : `Episódios ${item.rangeStart}–${item.rangeEnd}`
              : t.fullPackBadge
            : item.episodeNumber
              ? lang === "en"
                ? `Episode ${String(item.episodeNumber).padStart(2, "0")}`
                : `Episódio ${String(item.episodeNumber).padStart(2, "0")}`
              : item.codecTag,
          episodeNumber: item.episodeNumber,
          coverUrl,
          exactTargetFolder,
        });
        pushToast(
          added.state === "queued"
            ? lang === "pt-BR"
              ? `Na fila sequencial (#${added.queuePosition ?? 1})`
              : `Queued (#${added.queuePosition ?? 1})`
            : lang === "pt-BR"
              ? "Baixando agora"
              : "Downloading now",
          `${animeTitle} (${item.seeders} seeders)`,
          "success",
        );
      } catch (err) {
        pushToast(
          lang === "pt-BR"
            ? "Falha ao adicionar torrent"
            : "Failed to add torrent",
          String(err),
          "error",
        );
      }
    },
    [lang, pushToast, t.fullPackBadge],
  );

  // Smart Folder-Aware Full Season / Missing-Only Download
  const handleDownloadFullSeason = useCallback(
    async (
      hub: UnifiedAnimeHub | null,
      preview: CatalogMediaItem | null,
      preferredCodec = "Todos",
      skipDialogRootDir?: string | null,
      exactTargetFolder?: string | null,
    ) => {
      const targetMedia = hub?.media ?? preview;
      if (!targetMedia || !isTauriRuntime()) return;

      const resolvedExactFolder =
        exactTargetFolder ??
        (hub && hub.downloadedEpisodes.length > 0 ? hub.localFolderPath : null);

      let chosenFolder = skipDialogRootDir ?? null;
      if (!resolvedExactFolder && !chosenFolder) {
        chosenFolder = await pickFolderDialog(
          lang === "pt-BR"
            ? `Escolher pasta onde salvar ${targetMedia.displayTitle}`
            : `Choose folder to save ${targetMedia.displayTitle}`,
          p2pSnapshot?.defaultDownloadDir,
        );
        if (!chosenFolder) return;
      }

      setBatchDownloading(true);
      try {
        const res = await api.p2pDownloadFullAnime({
          slugOrUrl: hub?.darkmahouUrl || hub?.darkmahouSlug || null,
          fallbackTitle:
            lang === "en" && targetMedia.titleEnglish
              ? targetMedia.titleEnglish
              : targetMedia.titleRomaji || targetMedia.displayTitle,
          malId: targetMedia.malId,
          coverUrl: targetMedia.coverUrl,
          preferredCodec:
            preferredCodec === "Todos" ? "1080p HEVC" : preferredCodec,
          customRootDir: chosenFolder,
          exactTargetFolder: resolvedExactFolder,
          lang,
        });

        if (res.queuedCount === 0 && res.skippedExistingCount > 0) {
          pushToast(
            lang === "pt-BR"
              ? "Pasta já está completa!"
              : "Folder is already up to date!",
            lang === "pt-BR"
              ? `${res.skippedExistingCount} episódio(s) já encontrados na pasta.`
              : `${res.skippedExistingCount} episode(s) already on disk.`,
            "info",
          );
        } else {
          const skippedMsg =
            res.skippedExistingCount > 0
              ? lang === "pt-BR"
                ? ` (${res.skippedExistingCount} já na pasta ignorados)`
                : ` (${res.skippedExistingCount} existing skipped)`
              : "";
          pushToast(
            lang === "pt-BR"
              ? `${res.queuedCount} episódio(s) na fila (1 por vez)${skippedMsg}`
              : `${res.queuedCount} episode(s) queued (1 at a time)${skippedMsg}`,
            res.targetFolder,
            "success",
          );
          setPreviewAnime(null);
          setSection("downloads");
        }
        void refreshLibraryFolders();
      } catch (err) {
        pushToast(
          lang === "pt-BR"
            ? "Não foi possível montar os episódios"
            : "Could not build episode queue",
          String(err),
          "error",
        );
      } finally {
        setBatchDownloading(false);
      }
    },
    [lang, p2pSnapshot?.defaultDownloadDir, pushToast, refreshLibraryFolders],
  );

  // Toggle Auto-Sync inside Modal
  const handleToggleHubAutoSync = useCallback(
    async (hub: UnifiedAnimeHub, nextEnabled: boolean) => {
      if (!isTauriRuntime()) return;
      try {
        await api.setAnimeAutoSync({
          anilistId: hub.media.anilistId,
          malId: hub.media.malId,
          animeTitle: hub.media.titleRomaji || hub.media.displayTitle,
          coverUrl: hub.media.coverUrl,
          darkmahouSlug: hub.darkmahouSlug,
          customRootDir:
            hub.downloadedEpisodes.length > 0 ? hub.localFolderPath : null,
          enabled: nextEnabled,
        });
        setAnimeHub((prev) =>
          prev ? { ...prev, autoSyncEnabled: nextEnabled } : prev,
        );
        pushToast(
          nextEnabled
            ? lang === "pt-BR"
              ? "Download Automático ativado"
              : "Auto-Download enabled"
            : lang === "pt-BR"
              ? "Download Automático desativado"
              : "Auto-Download disabled",
          nextEnabled
            ? lang === "pt-BR"
              ? "Os episódios faltantes e novos lançamentos entrarão na fila automaticamente."
              : "Missing and newly aired episodes will queue automatically."
            : hub.media.displayTitle,
          "success",
        );
        void refreshLibraryFolders();
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      }
    },
    [lang, pushToast, refreshLibraryFolders, t.errorTitle],
  );

  // Scan all folders (Animes + Series) + run auto-sync pass
  // NÃO não é salvo: o aviso volta a cada abertura até atualizar.
  const checkUpdate = useCallback(
    async (manual: boolean) => {
      if (!isTauriRuntime()) return;
      try {
        const info = await api.updateCheck();
        if (info) {
          setUpdateInfo(info);
          setUpdateModal("update");
        } else if (manual) {
          pushToast(lang === "pt-BR" ? "Você já tem a versão mais nova" : "You're up to date", undefined, "success");
        }
      } catch (err) {
        if (manual) pushToast(t.errorTitle, String(err), "error");
      }
    },
    [lang, pushToast, t.errorTitle],
  );
  const checkUpdateRef = useRef(checkUpdate);
  checkUpdateRef.current = checkUpdate;
  useEffect(() => {
    void api.updateTakeNotes().then((notes) => {
      if (notes) {
        setUpdateInfo(notes);
        setUpdateModal("whatsNew");
      }
    });
    const first = window.setTimeout(() => void checkUpdateRef.current(false), 8_000);
    const every = window.setInterval(() => void checkUpdateRef.current(false), 6 * 3600 * 1000);
    const un = api.onUpdateCheckRequested(() => void checkUpdateRef.current(true));
    return () => {
      window.clearTimeout(first);
      window.clearInterval(every);
      void un.then((f) => f());
    };
  }, []);

  const handleScanAndSyncAll = useCallback(async () => {
    if (!isTauriRuntime()) return;
    setScanningLibrary(true);
    // 1) Escaneia e mostra na hora.
    try {
      const [items, seriesList, offlineList] = await Promise.all([
        api.scanAnimeLibrary(),
        api.listTrackedSeriesFolders().catch(() => [] as SeriesFolderStatus[]),
        api.mangaScanOfflineLibrary().catch(() => [] as OfflineMangaFolder[]),
      ]);
      setLibraryFolders(items);
      setTrackedSeries(seriesList);
      setOfflineMangas(offlineList);
      pushToast(
        lang === "pt-BR" ? "Pastas verificadas" : "Folders scanned",
        lang === "pt-BR"
          ? `${items.length} anime(s) e ${seriesList.length} série(s). Procurando episódios faltantes…`
          : `${items.length} anime & ${seriesList.length} series. Looking for missing episodes…`,
        "info",
      );
    } catch (err) {
      pushToast(t.errorTitle, String(err), "error");
      return;
    } finally {
      setScanningLibrary(false);
    }
    // 2) Auto-sync em segundo plano (não segura a tela).
    void Promise.all([
      api.runLibraryAutoSync(),
      api.runSeriesAutoSync().catch(() => ({
        checkedSeries: 0,
        queuedEpisodes: 0,
        updatedSeries: [] as string[],
      })),
    ])
      .then(([animeSum, seriesSum]) => {
        const totalQueued = animeSum.queuedEpisodes + seriesSum.queuedEpisodes;
        if (totalQueued > 0) {
          pushToast(
            lang === "pt-BR"
              ? `${totalQueued} episódio(s) faltante(s) enfileirado(s)`
              : `${totalQueued} missing episode(s) queued`,
            [...animeSum.updatedAnimes, ...seriesSum.updatedSeries].join(", "),
            "success",
          );
        }
      })
      .catch((err) => pushToast(t.errorTitle, String(err), "error"));
  }, [lang, pushToast, t.errorTitle]);

  const handleCompleteFolderMissing = useCallback(
    (folder: LocalLibraryFolderItem) => {
      void handleDownloadFullSeason(
        null,
        {
          anilistId: folder.anilistId ?? 0,
          malId: folder.malId,
          malUrl: null,
          titleRomaji: folder.displayTitle,
          titleEnglish: null,
          titleNative: null,
          displayTitle: folder.displayTitle,
          coverUrl: folder.coverUrl || "",
          bannerUrl: null,
          synopsis: null,
          score: null,
          popularity: null,
          statusPt: folder.statusPt,
          rawStatus: folder.isReleasing ? "RELEASING" : "FINISHED",
          formatPt: "Série TV",
          seasonLabelPt: null,
          season: null,
          seasonYear: null,
          totalEpisodes: folder.totalEpisodes,
          nextEpisode: null,
          nextAiringAt: null,
          weekdayPt: null,
          airingTimeBrt: null,
          studio: null,
          genresPt: [],
          trailerUrl: null,
        },
        "1080p HEVC",
        null,
        folder.folderPath,
      );
    },
    [handleDownloadFullSeason],
  );

  const handleToggleFolderAutoSync = useCallback(
    async (folder: LocalLibraryFolderItem, enabled: boolean) => {
      if (!isTauriRuntime()) return;
      try {
        await api.setAnimeAutoSync({
          anilistId: folder.anilistId,
          malId: folder.malId,
          animeTitle: folder.displayTitle,
          coverUrl: folder.coverUrl,
          customRootDir: folder.folderPath,
          enabled,
        });
        await refreshLibraryFolders();
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      }
    },
    [pushToast, refreshLibraryFolders, t.errorTitle],
  );

  const handleChooseDefaultFolder = useCallback(async () => {
    const chosen = await pickFolderDialog(
      lang === "pt-BR"
        ? "Escolher pasta raiz de Animes"
        : "Choose root Anime folder",
      p2pSnapshot?.defaultDownloadDir,
    );
    if (!chosen) return;
    try {
      const saved = await api.p2pSetDefaultDir(chosen);
      const [snap, dirs] = await Promise.all([
        api.p2pGetSnapshot(),
        api.getMediaDownloadDirs().catch(() => mediaDirs),
      ]);
      setP2pSnapshot(snap);
      setMediaDirs(dirs);
      await refreshLibraryFolders();
      pushToast(
        lang === "pt-BR" ? "Pasta de animes atualizada" : "Anime folder updated",
        saved,
        "success",
      );
    } catch (err) {
      pushToast(t.errorTitle, String(err), "error");
    }
  }, [lang, mediaDirs, p2pSnapshot?.defaultDownloadDir, pushToast, refreshLibraryFolders, t.errorTitle]);

  const handleChooseCinemaFolder = useCallback(async () => {
    const chosen = await pickFolderDialog(
      lang === "pt-BR"
        ? "Escolher pasta para Filmes e Séries"
        : "Choose Movies & TV Series folder",
      mediaDirs.cinemaDir || p2pSnapshot?.defaultDownloadDir,
    );
    if (!chosen) return;
    try {
      const saved = await api.setCinemaDownloadDir(chosen);
      const dirs = await api.getMediaDownloadDirs();
      setMediaDirs(dirs);
      pushToast(
        lang === "pt-BR"
          ? "Pasta de Filmes & Séries atualizada"
          : "Movies & Series folder updated",
        saved,
        "success",
      );
    } catch (err) {
      pushToast(t.errorTitle, String(err), "error");
    }
  }, [lang, mediaDirs.cinemaDir, p2pSnapshot?.defaultDownloadDir, pushToast, t.errorTitle]);

  const handleChooseMangaFolder = useCallback(async () => {
    const chosen = await pickFolderDialog(
      lang === "pt-BR"
        ? "Escolher pasta raiz para Mangás (.CBZ Offline)"
        : "Choose root Manga (.CBZ Offline) folder",
      mediaDirs.mangaDir || p2pSnapshot?.defaultDownloadDir,
    );
    if (!chosen) return;
    try {
      const saved = await api.setMangaDownloadDir(chosen);
      const [dirs, scanned] = await Promise.all([
        api.getMediaDownloadDirs(),
        api.mangaScanOfflineLibrary().catch(() => [] as OfflineMangaFolder[]),
      ]);
      setMediaDirs(dirs);
      setOfflineMangas(scanned);
      pushToast(
        lang === "pt-BR"
          ? `Pasta de Mangás atualizada (${scanned.length} mangá(s) offline detectado(s))`
          : `Manga folder updated (${scanned.length} offline manga(s) detected)`,
        saved,
        "success",
      );
    } catch (err) {
      pushToast(t.errorTitle, String(err), "error");
    }
  }, [lang, mediaDirs.mangaDir, p2pSnapshot?.defaultDownloadDir, pushToast, t.errorTitle]);

  const handleOpenOfflineManga = useCallback(
    (folder: OfflineMangaFolder) => {
      if (folder.chapters.length === 0) return;
      // Reader expects newest-first chapter ordering (index 0 = highest chapter)
      const ordered = [...folder.chapters].reverse();
      const chapters: MangaChapterItem[] = ordered.map((ch) => ({
        id: `cbz:${ch.cbzPath}`,
        sourceId: "local_cbz",
        sourceName: "Offline CBZ",
        title: ch.title,
        chapterNumber: ch.chapterNumber,
        unitKey: ch.unitKey,
        url: ch.cbzPath,
        dateLabel: "Offline CBZ",
      }));
      const tracked = mangaLibLookup.byNormTitle.get(
        normalizeMangaLookup(folder.mangaTitle),
      );
      const cover = tracked?.coverUrl || folder.coverUrl || "";
      const mangaObj: MangaMediaItem = {
        id: tracked?.entryKey || `offline:${normalizeMangaLookup(folder.mangaTitle)}`,
        anilistId: tracked?.anilistId ?? null,
        malId: tracked?.malId ?? null,
        title: folder.mangaTitle,
        titleEnglish: folder.mangaTitle,
        titleNative: tracked?.titleAlt ?? null,
        coverUrl: cover,
        bannerUrl: null,
        synopsis: null,
        score: tracked?.score ?? null,
        country: "KR",
        kindLabelPt: "Offline CBZ",
        kindLabelEn: "Offline CBZ",
        statusPt: `${folder.chapterCount} CBZ Offline`,
        statusEn: `${folder.chapterCount} Offline CBZ`,
        rawStatus: "RELEASING",
        totalChapters: tracked?.totalUnits ?? folder.chapterCount,
        genres: tracked?.genres ?? [],
        author: tracked?.author ?? null,
        sourceHint: "Offline CBZ",
        sourceUrl: folder.folderPath,
      };
      const entryInput: UpsertEntryInput = {
        entryKey: tracked?.entryKey || `manga:${normalizeMangaLookup(folder.mangaTitle)}`,
        mediaKind: "manga",
        title: folder.mangaTitle,
        titleAlt: tracked?.titleAlt ?? null,
        aliases: tracked?.aliases ?? [],
        coverUrl: cover,
        anilistId: tracked?.anilistId ?? null,
        malId: tracked?.malId ?? null,
        imdbId: null,
        totalUnits: tracked?.totalUnits ?? folder.chapterCount,
        score: tracked?.score ?? null,
        year: tracked?.year ?? null,
        genres: tracked?.genres ?? [],
        author: tracked?.author ?? null,
        sourceName: tracked?.sourceName || "Offline CBZ",
        sourceUrl: tracked?.sourceUrl || folder.folderPath,
      };
      setActiveMangaLibEntry(tracked ?? null);
      // Start at the oldest/first chapter (last index in newest-first array)
      setReaderSession({
        manga: mangaObj,
        chapters,
        startIndex: Math.max(chapters.length - 1, 0),
        entryInput,
      });
    },
    [mangaLibLookup],
  );

  const handleOpenLocalCbzFile = useCallback(async () => {
    const filePath = await pickFileDialog(
      lang === "pt-BR"
        ? "Abrir arquivo de Mangá (.cbz / .zip)"
        : "Open Manga archive (.cbz / .zip)",
      [{ name: "Manga CBZ Archive", extensions: ["cbz", "zip"] }],
    );
    if (!filePath) return;
    const baseName =
      filePath
        .split(/[/\\]/)
        .pop()
        ?.replace(/\.(cbz|zip)$/i, "") || "Local CBZ";
    const chapter: MangaChapterItem = {
      id: `cbz:${filePath}`,
      sourceId: "local_cbz",
      sourceName: "Offline CBZ",
      title: baseName,
      chapterNumber: null,
      unitKey: `cbz:${baseName}`,
      url: filePath,
      dateLabel: "Offline CBZ",
    };
    const mangaObj: MangaMediaItem = {
      id: `offline_file:${baseName}`,
      anilistId: null,
      malId: null,
      title: baseName,
      titleEnglish: baseName,
      titleNative: null,
      coverUrl: "",
      bannerUrl: null,
      synopsis: null,
      score: null,
      country: "JP",
      kindLabelPt: "Arquivo CBZ Local",
      kindLabelEn: "Local CBZ File",
      statusPt: "Offline",
      statusEn: "Offline",
      rawStatus: "FINISHED",
      totalChapters: 1,
      genres: [],
      author: null,
      sourceHint: "Offline CBZ",
      sourceUrl: filePath,
    };
    const entryInput: UpsertEntryInput = {
      entryKey: `manga:${normalizeMangaLookup(baseName)}`,
      mediaKind: "manga",
      title: baseName,
      titleAlt: null,
      aliases: [],
      coverUrl: "",
      anilistId: null,
      malId: null,
      imdbId: null,
      totalUnits: 1,
      score: null,
      year: null,
      genres: [],
      author: null,
      sourceName: "Offline CBZ",
      sourceUrl: filePath,
    };
    setActiveMangaLibEntry(null);
    setReaderSession({
      manga: mangaObj,
      chapters: [chapter],
      startIndex: 0,
      entryInput,
    });
  }, [lang]);

  const handleAddManualMagnet = useCallback(
    async (magnet: string, title: string) => {
      try {
        await api.p2pAddDownload({
          magnetOrUrl: magnet,
          animeTitle: title,
        });
        pushToast(
          lang === "pt-BR" ? "Adicionado na fila" : "Added to queue",
          title,
          "success",
        );
      } catch (err) {
        pushToast(t.errorTitle, String(err), "error");
      }
    },
    [lang, pushToast, t.errorTitle],
  );

  const feedOptions: Array<{ id: CatalogFeedKind; label: string }> = [
    { id: "trending", label: t.feedTrending },
    { id: "recent_episodes", label: t.feedRecentEpisodes },
    { id: "season_current", label: t.feedCurrentSeason },
    { id: "season_upcoming", label: t.feedUpcoming },
    { id: "top_rated", label: t.feedTopRated },
    { id: "popular", label: t.feedPopular },
    { id: "custom_season", label: t.feedCustomSeason },
  ];

  const seasonOptions =
    lang === "pt-BR"
      ? [
          { value: "WINTER", label: "Inverno (Jan–Mar)" },
          { value: "SPRING", label: "Primavera (Abr–Jun)" },
          { value: "SUMMER", label: "Verão (Jul–Set)" },
          { value: "FALL", label: "Outono (Out–Dez)" },
        ]
      : [
          { value: "WINTER", label: "Winter (Jan–Mar)" },
          { value: "SPRING", label: "Spring (Apr–Jun)" },
          { value: "SUMMER", label: "Summer (Jul–Sep)" },
          { value: "FALL", label: "Fall (Oct–Dec)" },
        ];

  return (
    <div className="relative min-h-screen w-full text-[#F8F9FC]">
      <WallpaperBackdrop
        mode={isCinemaMode ? "cinema" : "anime"}
        theme={studioSettings.theme}
        rule={resolveWallpaperRuleForSection(studioSettings, section)}
        opacityPct={studioSettings.wallpapers.opacity}
        blurPx={studioSettings.wallpapers.blurPx}
        particlesEnabled={studioSettings.wallpapers.particlesEnabled}
        wallpapers={activeWallpaperPool}
        activeIndex={activeWallpaperIdx}
        onChangeIndex={setActiveWallpaperIdx}
        overrideImageUrl={
          previewCinema?.backdropUrl ?? previewAnime?.bannerUrl ?? null
        }
        paused={wallpaperPaused}
      />

      <div className="relative z-10 flex min-h-screen flex-col">
        <TopNavBar
          lang={lang}
          onChangeLang={handleChangeLang}
          activeSection={section}
          onSelectSection={(next) => {
            if (next !== section && searchInput) setSearchInput("");
            setSection(next);
          }}
          searchValue={searchInput}
          onSearchChange={setSearchInput}
          searching={
            (isCinemaMode
              ? loadingCinema
              : section === "manga"
                ? loadingManga
                : loadingCatalog) && debouncedSearch.length >= 2
          }
          p2pSnapshot={p2pSnapshot}
          currentWallpaper={currentWallpaper}
          wallpaperPaused={wallpaperPaused}
          onToggleWallpaper={() => setWallpaperPaused((p) => !p)}
          onPrevWallpaper={() =>
            setActiveWallpaperIdx(
              (i) =>
                (i - 1 + activeWallpaperPool.length) %
                Math.max(activeWallpaperPool.length, 1),
            )
          }
          onNextWallpaper={() =>
            setActiveWallpaperIdx(
              (i) => (i + 1) % Math.max(activeWallpaperPool.length, 1),
            )
          }
          onOpenWallpaperItem={handleOpenWallpaperItem}
          favoritesCount={libraryStats.totalFavorites}
          onOpenFeedback={() => setFeedbackOpen(true)}
          updateVersion={updateInfo && updateModal !== "whatsNew" ? updateInfo.version : null}
          onOpenUpdate={() => setUpdateModal("update")}
          onOpenSettings={() => {
            setSettingsTab("appearance");
            setSettingsTabNonce((n) => n + 1);
            setSection("settings");
          }}
        />

        <main className="mx-auto w-full max-w-[1600px] flex-1 px-4 py-6 sm:px-7 sm:py-8">
          {section === "explore" && (
            <div className="space-y-7">
              {debouncedSearch.length < 2 && heroItems.length > 0 && (
                <HeroSpotlight
                  lang={lang}
                  items={heroItems}
                  onSelectAnime={(item) => void openAnimeHub(item)}
                  onDownloadFullAnime={(item) =>
                    void handleDownloadFullSeason(null, item)
                  }
                  onOpenExternal={(url) => void api.openExternalLink(url)}
                />
              )}

              {debouncedSearch.length < 2 && (
                <ContinueWatchingRow
                  lang={lang}
                  categories={CONTINUE_ANIME}
                  onPlay={setPlayerLaunch}
                  onLibraryEntryUpdated={() => void refreshUserLibraryState()}
                />
              )}

              <section className="yozora-stage space-y-4 rounded-2xl p-4 sm:p-5">
                <div className="flex flex-col justify-between gap-3 lg:flex-row lg:items-center">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {feedOptions.map((opt) => {
                      const active =
                        debouncedSearch.length < 2 && feed === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          onClick={() => {
                            if (searchInput) setSearchInput("");
                            setFeed(opt.id);
                          }}
                          className={`relative cursor-pointer px-3.5 py-2 text-xs font-semibold transition-colors ${
                            active
                              ? "text-white"
                              : "text-[#C5CBE0] hover:text-white"
                          }`}
                        >
                          {active && (
                            <motion.span
                              layoutId="explore-feed-pill"
                              transition={{
                                type: "spring",
                                bounce: 0,
                                duration: 0.3,
                              }}
                              className="anime-tab-chip absolute inset-0 bg-[#FF2E63]"
                            />
                          )}
                          <span className="relative z-10 font-display">
                            {opt.label}
                          </span>
                        </button>
                      );
                    })}
                  </div>

                  <div className="flex flex-wrap items-center gap-2">
                    {feed === "custom_season" && debouncedSearch.length < 2 && (
                      <>
                        <select
                          value={customSeason}
                          onChange={(e) => setCustomSeason(e.target.value)}
                          className="h-9 rounded-lg border border-white/15 bg-[#090D1A]/85 px-3 text-xs font-medium text-white"
                        >
                          {seasonOptions.map((s) => (
                            <option key={s.value} value={s.value}>
                              {s.label}
                            </option>
                          ))}
                        </select>

                        <select
                          value={customYear}
                          onChange={(e) =>
                            setCustomYear(Number(e.target.value))
                          }
                          className="h-9 rounded-lg border border-white/15 bg-[#090D1A]/85 px-3 font-mono text-xs font-medium text-white"
                        >
                          {YEAR_OPTIONS.map((y) => (
                            <option key={y} value={y}>
                              {y}
                            </option>
                          ))}
                        </select>
                      </>
                    )}

                    <select
                      value={genre}
                      onChange={(e) => setGenre(e.target.value)}
                      className="h-9 rounded-lg border border-white/15 bg-[#090D1A]/85 px-3 text-xs font-medium text-white"
                    >
                      {GENRE_VALUES.map((g) => (
                        <option key={g.value} value={g.value}>
                          {g.value === "Todos"
                            ? t.allGenres
                            : localizeGenre(g.pt, lang)}
                        </option>
                      ))}
                    </select>

                    <button
                      type="button"
                      onClick={() => void loadCatalog(1, false, true)}
                      className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-[#090D1A]/85 text-[#C5CBE0] hover:text-white"
                    >
                      <RefreshCw
                        className={`h-3.5 w-3.5 ${loadingCatalog ? "animate-spin text-[#FF2E63]" : ""}`}
                      />
                    </button>
                  </div>
                </div>

                <div className="flex items-baseline justify-between border-t border-white/[0.08] pt-3">
                  <div>
                    <h2 className="font-display text-lg font-bold text-white sm:text-xl">
                      {catalogTitle}
                    </h2>
                    <p className="text-xs text-[#9DA6C2]">{catalogSubtitle}</p>
                  </div>
                  <span className="font-mono text-xs text-[#9DA6C2]">
                    {t.titlesCount(catalogItems.length)}
                  </span>
                </div>
              </section>

              {catalogError ? (
                <div className="yozora-stage space-y-3 rounded-2xl p-8 text-center text-sm text-[#FFD1DC]">
                  <div>{catalogError}</div>
                  <button
                    type="button"
                    onClick={() => void loadCatalog(1, false, true)}
                    className="anime-btn-crimson mx-auto h-9 px-4 text-xs"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>{lang === "pt-BR" ? "Tentar novamente" : "Retry"}</span>
                  </button>
                </div>
              ) : loadingCatalog ? (
                <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                  {Array.from({ length: 18 }).map((_, idx) => (
                    <AnimeCardSkeleton key={idx} />
                  ))}
                </div>
              ) : catalogItems.length === 0 ? (
                <div className="yozora-stage space-y-3 rounded-2xl p-12 text-center text-sm text-[#C5CBE0]">
                  <div>{t.emptyCatalog}</div>
                  <button
                    type="button"
                    onClick={() => void loadCatalog(1, false, true)}
                    className="anime-btn-ghost mx-auto h-9 px-4 text-xs"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>
                      {lang === "pt-BR" ? "Recarregar aba" : "Reload tab"}
                    </span>
                  </button>
                </div>
              ) : (
                <>
                  <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                    {catalogItems.map((anime, idx) => (
                      <AnimeCard
                        key={anime.anilistId}
                        anime={anime}
                        lang={lang}
                        livingCovers={librarySettings.livingCoversEnabled}
                        index={idx}
                        onSelect={(selected) => void openAnimeHub(selected)}
                      />
                    ))}
                  </div>

                  <PaginationBar
                    lang={lang}
                    page={page}
                    hasNextPage={hasNextPage}
                    loading={loadingCatalog || loadingMore}
                    maxPages={50}
                    accent="crimson"
                    onChangePage={(nextPage) => {
                      void loadCatalog(nextPage, false);
                      window.scrollTo({ top: 0, behavior: "smooth" });
                    }}
                  />
                </>
              )}
            </div>
          )}

          {section === "cinema" && (
            <CinemaView
              lang={lang}
              feed={cinemaFeed}
              onChangeFeed={(f) => {
                setCinemaFeed(f);
                setCinemaPage(1);
              }}
              genre={cinemaGenre}
              onChangeGenre={(g) => {
                setCinemaGenre(g);
                setCinemaPage(1);
              }}
              searchActive={debouncedSearch.length >= 2}
              onClearSearch={() => setSearchInput("")}
              catalogTitle={cinemaTitle}
              catalogSubtitle={cinemaSubtitle}
              heroItems={cinemaHeroItems}
              items={cinemaItems}
              page={cinemaPage}
              hasNextPage={cinemaHasNextPage}
              onChangePage={(nextPage) => {
                setCinemaPage(nextPage);
                window.scrollTo({ top: 0, behavior: "smooth" });
              }}
              loading={loadingCinema}
              error={cinemaError}
              onRefresh={() => void loadCinemaCatalog(true)}
              onSelectItem={(item) => void openCinemaHub(item, undefined, null)}
              onHoverItem={handleHoverCinema}
              onOpenExternal={(url) => void api.openExternalLink(url)}
              livingCovers={librarySettings.livingCoversEnabled}
              continueSlot={
                <ContinueWatchingRow lang={lang} categories={CONTINUE_CINEMA} accent="gold" onPlay={setPlayerLaunch} />
              }
            />
          )}

          {section === "manga" && (
            <MangaView
              lang={lang}
              feed={mangaFeed}
              onChangeFeed={(f) => {
                setMangaFeed(f);
                setMangaPage(1);
              }}
              genre={mangaGenre}
              onChangeGenre={(g) => {
                setMangaGenre(g);
                setMangaPage(1);
              }}
              statusFilter={mangaStatus}
              onChangeStatusFilter={(s) => {
                setMangaStatus(s);
                setMangaPage(1);
              }}
              searchActive={debouncedSearch.length >= 2}
              onClearSearch={() => setSearchInput("")}
              catalogTitle={mangaTitle}
              catalogSubtitle={mangaSubtitle}
              heroItems={mangaHeroItems}
              items={mangaItems}
              page={mangaPage}
              hasNextPage={mangaHasNextPage}
              onChangePage={(nextPage) => {
                setMangaPage(nextPage);
                window.scrollTo({ top: 0, behavior: "smooth" });
              }}
              loading={loadingManga}
              error={mangaError}
              livingCovers={librarySettings.livingCoversEnabled}
              libraryLookup={mangaLibLookup}
              offlineMangas={offlineMangas}
              onOpenOfflineManga={handleOpenOfflineManga}
              onOpenLocalCbzFile={() => void handleOpenLocalCbzFile()}
              onChooseMangaFolder={() => void handleChooseMangaFolder()}
              onRefresh={() => void loadMangaCatalog(true)}
              onSelectManga={(item) => void openMangaHub(item)}
            />
          )}

          {section === "library" && (
            <LibraryView
              lang={lang}
              searchQuery={debouncedSearch}
              livingCovers={librarySettings.livingCoversEnabled}
              customLists={customLists}
              settings={librarySettings}
              stats={libraryStats}
              cloudAccountsCount={cloudAccounts.length}
              onRefreshLibraryState={refreshUserLibraryState}
              onUpdateSettings={handleUpdateLibrarySettings}
              onOpenCloudSettings={() => {
                setSettingsTab("cloud");
                setSettingsTabNonce((n) => n + 1);
                setSection("settings");
              }}
              onOpenEntry={(entry) => {
                if (entry.mediaKind === "manga") {
                  void openMangaHub({
                    id: entry.entryKey,
                    anilistId: entry.anilistId,
                    malId: entry.malId,
                    title: entry.title,
                    titleEnglish: entry.title,
                    titleNative: entry.titleAlt,
                    coverUrl: entry.coverUrl,
                    bannerUrl: null,
                    synopsis: null,
                    score: entry.score,
                    country: "KR",
                    kindLabelPt: "Manhwa / Mangá",
                    kindLabelEn: "Manga / Manhwa",
                    statusPt: "Biblioteca",
                    statusEn: "Library",
                    rawStatus: "RELEASING",
                    totalChapters: entry.totalUnits,
                    genres: entry.genres,
                    author: entry.author,
                    sourceHint: entry.sourceName,
                    sourceUrl: entry.sourceUrl,
                  });
                } else if (entry.mediaKind === "anime") {
                  void openAnimeHub({
                    anilistId: entry.anilistId ?? 0,
                    malId: entry.malId,
                    malUrl: entry.malId
                      ? `https://myanimelist.net/anime/${entry.malId}`
                      : null,
                    titleRomaji: entry.title,
                    titleEnglish: entry.titleAlt,
                    titleNative: null,
                    displayTitle: entry.title,
                    coverUrl: entry.coverUrl,
                    bannerUrl: null,
                    synopsis: null,
                    score: entry.score,
                    popularity: null,
                    statusPt: "Catálogo",
                    rawStatus: "FINISHED",
                    formatPt: "Série TV",
                    seasonLabelPt: entry.year,
                    season: null,
                    seasonYear: entry.year ? Number(entry.year) : null,
                    totalEpisodes: entry.totalUnits,
                    nextEpisode: null,
                    nextAiringAt: null,
                    weekdayPt: null,
                    airingTimeBrt: null,
                    studio: null,
                    genresPt: entry.genres,
                    trailerUrl: null,
                  });
                } else {
                  void openCinemaHub(
                    {
                      imdbId: entry.imdbId || entry.entryKey.replace(/^(movie|series):/, ""),
                      imdbUrl: entry.imdbId
                        ? `https://www.imdb.com/pt/title/${entry.imdbId}/`
                        : "https://www.imdb.com/pt/",
                      mediaType: entry.mediaKind === "series" ? "series" : "movie",
                      titlePt: entry.title,
                      titleOriginal: entry.titleAlt || entry.title,
                      year: entry.year,
                      runtime: null,
                      imdbRating: entry.score,
                      voteCount: null,
                      metascore: null,
                      posterUrl: entry.coverUrl,
                      backdropUrl: null,
                      logoUrl: null,
                      synopsis: null,
                      genres: entry.genres,
                      director: null,
                      trailerUrl: null,
                    },
                    undefined,
                    null,
                  );
                }
              }}
              onToast={pushToast}
            />
          )}

          {section === "schedule" && (
            <ScheduleView
              lang={lang}
              onSelectAnime={(item) => void openAnimeHub(item)}
              onSelectCinema={(item) =>
                void openCinemaHub(item, undefined, null)
              }
              onSelectManga={(item) => void openMangaHub(item)}
            />
          )}

          {section === "settings" && (
            <SettingsView
              onCheckUpdate={() => checkUpdate(true)}
              onOpenFeedback={() => setFeedbackOpen(true)}
              lang={lang}
              onChangeLang={handleChangeLang}
              initialTab={settingsTab}
              tabNonce={settingsTabNonce}
              studioSettings={studioSettings}
              onUpdateStudioSettings={handleUpdateStudioSettings}
              librarySettings={librarySettings}
              onUpdateLibrarySettings={handleUpdateLibrarySettings}
              mediaDirs={mediaDirs}
              onChooseAnimeFolder={() => void handleChooseDefaultFolder()}
              onChooseCinemaFolder={() => void handleChooseCinemaFolder()}
              onChooseMangaFolder={() => void handleChooseMangaFolder()}
              cloudAccounts={cloudAccounts}
              onRefreshLibraryState={refreshUserLibraryState}
              onToast={pushToast}
            />
          )}

          {section === "downloads" && (
            <DownloadsView
              lang={lang}
              snapshot={p2pSnapshot}
              mediaDirs={mediaDirs}
              libraryFolders={libraryFolders}
              trackedSeries={trackedSeries}
              cbzJobs={cbzJobs}
              offlineMangas={offlineMangas}
              scanningLibrary={scanningLibrary}
              onScanAndSyncAll={() => void handleScanAndSyncAll()}
              onCompleteFolderMissing={handleCompleteFolderMissing}
              onToggleFolderAutoSync={(f, en) =>
                void handleToggleFolderAutoSync(f, en)
              }
              onCompleteSeriesMissing={(s) =>
                void handleDownloadSeriesSeason(
                  {
                    imdbId: s.imdbId,
                    imdbUrl: `https://www.imdb.com/pt/title/${s.imdbId}/`,
                    mediaType: "series",
                    titlePt: s.title,
                    titleOriginal: s.titleOriginal,
                    year: null,
                    runtime: null,
                    imdbRating: null,
                    voteCount: null,
                    metascore: null,
                    posterUrl: s.posterUrl || "",
                    backdropUrl: null,
                    logoUrl: null,
                    synopsis: null,
                    genres: [],
                    director: null,
                    trailerUrl: null,
                  },
                  s.season,
                  s.airedEpisodes,
                  s.autoSubtitlePtbr,
                )
              }
              onToggleSeriesAutoSync={(s, en) =>
                void handleToggleSeriesAutoSync(
                  {
                    imdbId: s.imdbId,
                    imdbUrl: `https://www.imdb.com/pt/title/${s.imdbId}/`,
                    mediaType: "series",
                    titlePt: s.title,
                    titleOriginal: s.titleOriginal,
                    year: null,
                    runtime: null,
                    imdbRating: null,
                    voteCount: null,
                    metascore: null,
                    posterUrl: s.posterUrl || "",
                    backdropUrl: null,
                    logoUrl: null,
                    synopsis: null,
                    genres: [],
                    director: null,
                    trailerUrl: null,
                  },
                  s.season,
                  s.autoSubtitlePtbr,
                  en,
                )
              }
              onChooseDefaultFolder={() => void handleChooseDefaultFolder()}
              onChooseCinemaFolder={() => void handleChooseCinemaFolder()}
              onChooseMangaFolder={() => void handleChooseMangaFolder()}
              onCancelCbzJob={(jobId) =>
                void api.mangaCbzCancelJob(jobId).catch(() => {})
              }
              onClearFinishedCbzJobs={() =>
                void api
                  .mangaCbzClearFinished()
                  .then(() => api.mangaCbzGetJobs().then(setCbzJobs))
                  .catch(() => {})
              }
              onOpenOfflineManga={handleOpenOfflineManga}
              onOpenLocalCbzFile={() => void handleOpenLocalCbzFile()}
              onAddManualMagnet={handleAddManualMagnet}
              onPause={(id) => void api.p2pPause(id)}
              onResume={(id) => void api.p2pResume(id)}
              onRemove={(id, del) => void api.p2pRemove(id, del)}
              onClearCompleted={() => void api.p2pClearCompleted()}
              onWatchTorrent={(item) => setDownloadPick(item)}
              onRemoveCbzJob={(jobId) =>
                void api.mangaCbzRemoveJob(jobId).then(setCbzJobs).catch(() => {})
              }
              onDeleteOfflineManga={async (folder) => {
                try {
                  await api.mangaDeleteOfflineFolder(folder.folderPath);
                  setOfflineMangas((prev) => prev.filter((m) => m.folderPath !== folder.folderPath));
                  pushToast(lang === "pt-BR" ? "Mangá movido para a Lixeira" : "Manga moved to Recycle Bin", folder.mangaTitle, "success");
                } catch (err) {
                  pushToast(t.errorTitle, String(err), "error");
                }
              }}
              onDeleteAnimeFolder={async (folder) => {
                try {
                  await api.libraryDeleteAnimeFolder(folder.folderPath);
                  setLibraryFolders((prev) => prev.filter((f) => f.folderPath !== folder.folderPath));
                  pushToast(lang === "pt-BR" ? "Pasta movida para a Lixeira" : "Folder moved to Recycle Bin", folder.displayTitle, "success");
                } catch (err) {
                  pushToast(t.errorTitle, String(err), "error");
                }
              }}
              onStopTrackingSeries={async (series) => {
                try {
                  await api.seriesStopTracking(series.imdbId);
                  setTrackedSeries((prev) => prev.filter((s) => s.imdbId !== series.imdbId));
                } catch (err) {
                  pushToast(t.errorTitle, String(err), "error");
                }
              }}
              onOpenFolder={(p) => void api.openFolderInExplorer(p)}
            />
          )}
        </main>
      </div>

      <AnimeDetailModal
        lang={lang}
        open={Boolean(previewAnime)}
        previewItem={previewAnime}
        hub={animeHub}
        loading={loadingHub}
        batchDownloading={batchDownloading}
        error={hubError}
        progressMap={progressMap}
        openingLinkIds={openingLinkIds}
        onClose={() => {
          setPreviewAnime(null);
          setAnimeHub(null);
        }}
        onRefresh={() => {
          if (previewAnime) void openAnimeHub(previewAnime);
        }}
        onSelectAnime={(item) => void openAnimeHub(item)}
        onOpenExternalUrl={(url) => void api.openExternalLink(url)}
        onOpenLocalFolder={(p) => void api.openFolderInExplorer(p)}
        onToggleAutoSync={(hub, nextEn) =>
          void handleToggleHubAutoSync(hub, nextEn)
        }
        onDownloadDarkMahouEpisode={(
          link,
          epTitle,
          epNum,
          animeTitle,
          coverUrl,
          exactFolder,
        ) =>
          void handleDownloadDarkMahouEpisode(
            link,
            epTitle,
            epNum,
            animeTitle,
            coverUrl,
            exactFolder,
          )
        }
        onWatch={setPlayerLaunch}
        onDownloadNyaaTorrent={(item, animeTitle, coverUrl, exactFolder) =>
          void handleDownloadNyaaTorrent(
            item,
            animeTitle,
            coverUrl,
            exactFolder,
          )
        }
        onDownloadFullSeason={(hub, prev, codec) =>
          void handleDownloadFullSeason(hub, prev, codec)
        }
        libraryEntry={activeAnimeLibEntry}
        customLists={customLists}
        autoSave={librarySettings.autoSaveProgress}
        onToggleAutoSave={(next) =>
          void handleUpdateLibrarySettings({
            ...librarySettings,
            autoSaveProgress: next,
          })
        }
        onLibraryEntryUpdated={(entry) => {
          setActiveAnimeLibEntry(entry);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onLibraryEntryRemoved={() => {
          setActiveAnimeLibEntry(null);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onCreateList={handleCreateCustomList}
      />

      <CinemaDetailModal
        onWatch={setPlayerLaunch}
        lang={lang}
        open={Boolean(previewCinema)}
        previewItem={previewCinema}
        meta={cinemaMeta}
        torrentsSummary={cinemaTorrents}
        loadingMeta={loadingCinemaMeta}
        loadingTorrents={loadingCinemaTorrents}
        errorMeta={cinemaMetaError}
        errorTorrents={cinemaTorrentsError}
        selectedSeason={cinemaSeason}
        selectedEpisode={cinemaEpisode}
        onSelectSeasonEpisode={(s, e) => {
          setCinemaSeason(s);
          setCinemaEpisode(e);
          const activeMedia = cinemaMeta?.media ?? previewCinema;
          if (activeMedia) {
            void loadCinemaTorrents(activeMedia, s, e);
            void refreshActiveSeriesFolderStatus(activeMedia, cinemaMeta, s);
          }
        }}
        onSelectRelatedTitle={(rel) => void openCinemaHub(rel, undefined, null)}
        onClose={() => {
          setPreviewCinema(null);
          setCinemaMeta(null);
          setCinemaTorrents(null);
          setSeriesFolderStatus(null);
        }}
        onRefresh={() => {
          const activeMedia = cinemaMeta?.media ?? previewCinema;
          if (activeMedia) {
            void openCinemaHub(activeMedia, cinemaSeason, cinemaEpisode, true);
          }
        }}
        onOpenExternalUrl={(url) => void api.openExternalLink(url)}
        onOpenLocalFolder={(p) => void api.openFolderInExplorer(p)}
        seriesFolderStatus={seriesFolderStatus}
        seriesBatchDownloading={seriesBatchDownloading}
        onDownloadSeriesSeason={handleDownloadSeriesSeason}
        onToggleSeriesAutoSync={handleToggleSeriesAutoSync}
        onDownloadTorrent={handleDownloadCinemaTorrent}
        onDownloadSubtitleOnly={handleDownloadCinemaSubtitleOnly}
        cinemaDownloadDir={mediaDirs.cinemaDir}
        onChooseCinemaFolder={() => void handleChooseCinemaFolder()}
        libraryEntry={activeCinemaLibEntry}
        customLists={customLists}
        autoSave={librarySettings.autoSaveProgress}
        onToggleAutoSave={(next) =>
          void handleUpdateLibrarySettings({
            ...librarySettings,
            autoSaveProgress: next,
          })
        }
        onLibraryEntryUpdated={(entry) => {
          setActiveCinemaLibEntry(entry);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onLibraryEntryRemoved={() => {
          setActiveCinemaLibEntry(null);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onCreateList={handleCreateCustomList}
      />

      <MangaDetailModal
        lang={lang}
        open={Boolean(previewManga)}
        previewItem={previewManga}
        hub={mangaHub}
        loading={loadingMangaHub}
        error={mangaHubError}
        livingCovers={librarySettings.livingCoversEnabled}
        libraryEntry={activeMangaLibEntry}
        customLists={customLists}
        autoSave={librarySettings.autoSaveProgress}
        onToggleAutoSave={(next) =>
          void handleUpdateLibrarySettings({
            ...librarySettings,
            autoSaveProgress: next,
          })
        }
        onLibraryEntryUpdated={(entry) => {
          setActiveMangaLibEntry(entry);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onLibraryEntryRemoved={() => {
          setActiveMangaLibEntry(null);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onCreateList={handleCreateCustomList}
        onClose={() => {
          setPreviewManga(null);
          setMangaHub(null);
        }}
        onRefresh={() => {
          if (previewManga) void openMangaHub(previewManga);
        }}
        onSelectManga={(item) => void openMangaHub(item)}
        onOpenReader={(manga, chapters, startIndex, entryInput) =>
          setReaderSession({ manga, chapters, startIndex, entryInput })
        }
        onOpenExternal={(url) => void api.openExternalLink(url)}
        onToast={pushToast}
      />

      <MangaReaderModal
        lang={lang}
        open={Boolean(readerSession)}
        manga={readerSession?.manga ?? null}
        chapters={readerSession?.chapters ?? []}
        initialChapterIndex={readerSession?.startIndex ?? 0}
        entryInput={readerSession?.entryInput ?? null}
        libraryEntry={activeMangaLibEntry}
        librarySettings={librarySettings}
        onUpdateSettings={handleUpdateLibrarySettings}
        onLibraryEntryUpdated={(entry) => {
          setActiveMangaLibEntry(entry);
          void refreshUserLibraryState();
          scheduleAutoCloudSync();
        }}
        onClose={() => setReaderSession(null)}
        onToast={pushToast}
      />

      {downloadPick && (
        <PackPicker
          lang={lang}
          title={downloadPick.animeTitle || downloadPick.name}
          load={() => api.streamPackListP2p(downloadPick.infoHash)}
          sameTorrent={(src) => src.kind === "p2p" && src.infoHash === downloadPick.infoHash}
          onPick={(ep, list) => {
            const item = downloadPick;
            setDownloadPick(null);
            const single = list.length === 1;
            setPlayerLaunch({
              source: { kind: "p2p", torrentId: item.id, infoHash: item.infoHash, fileId: ep.fileId },
              title: item.animeTitle,
              subtitle: single ? (item.episodeLabel ?? item.name) : packEpisodeLabel(ep, lang === "pt-BR", isMultiSeason(list)),
              coverUrl: item.coverUrl,
              progressKey: single ? `torrent:${item.infoHash}` : `torrent:${item.infoHash}:file:${ep.fileId}`,
              episode: single ? item.episodeNumber : ep.extra ? null : ep.episode,
              // A aba Downloads é a dos animes (torrents do DarkMahou/Nyaa).
              category: "anime",
              groupKey: `torrent:${item.infoHash}`,
            });
          }}
          onClose={() => setDownloadPick(null)}
        />
      )}
      {playerLaunch && (
        <PlayerView
          lang={lang}
          launch={playerLaunch}
          onClose={() => setPlayerLaunch(null)}
          onSwitch={setPlayerLaunch}
          onToast={pushToast}
        />
      )}

      <UpdateModal
        lang={lang}
        info={updateModal ? updateInfo : null}
        mode={updateModal ?? "update"}
        onClose={() => {
          if (updateModal === "whatsNew") setUpdateInfo(null);
          setUpdateModal(null);
        }}
      />
      <FeedbackModal lang={lang} open={feedbackOpen} onClose={() => setFeedbackOpen(false)} onToast={pushToast} />

      <ToastStack toasts={toasts} onDismiss={dismissToast} overVideo={!!playerLaunch} />
    </div>
  );
}
