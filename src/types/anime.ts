import type { AppLanguage } from "../lib/i18n";

export type NavSection =
  | "explore"
  | "cinema"
  | "manga"
  | "library"
  | "schedule"
  | "downloads"
  | "settings";

export type MangaFeedKind =
  | "latest_chapters"
  | "top_today"
  | "top_week"
  | "top_month"
  | "new_releases"
  | "trending"
  | "manhwa"
  | "manhua"
  | "manga_jp"
  | "top_rated"
  | "popular"
  | "releasing";

export type CinemaFeedKind =
  | "releases"
  | "recent_aired"
  | "movies_popular"
  | "series_popular"
  | "movies_top"
  | "series_top"
  | "recent_uploads";

export type CatalogFeedKind =
  | "trending"
  | "recent_episodes"
  | "season_current"
  | "season_upcoming"
  | "top_rated"
  | "popular"
  | "custom_season";

export interface CatalogMediaItem {
  anilistId: number;
  malId: number | null;
  malUrl: string | null;
  titleRomaji: string;
  titleEnglish: string | null;
  titleNative: string | null;
  displayTitle: string;
  coverUrl: string;
  bannerUrl: string | null;
  synopsis: string | null;
  score: string | null;
  popularity: number | null;
  statusPt: string;
  rawStatus: string;
  formatPt: string;
  seasonLabelPt: string | null;
  season: string | null;
  seasonYear: number | null;
  totalEpisodes: number | null;
  nextEpisode: number | null;
  nextAiringAt: number | null;
  weekdayPt: string | null;
  airingTimeBrt: string | null;
  studio: string | null;
  genresPt: string[];
  trailerUrl: string | null;
}

export interface UnifiedCatalogResponse {
  feed: string;
  titlePt: string;
  subtitlePt: string;
  heroItems: CatalogMediaItem[];
  items: CatalogMediaItem[];
  hasNextPage: boolean;
}

export interface CharacterCard {
  id: number;
  name: string;
  rolePt: string;
  imageUrl: string;
  voiceActor: string | null;
}

export interface RelatedAnimeCard {
  relationPt: string;
  media: CatalogMediaItem;
}

export interface DownloadFormatLink {
  linkId: string;
  label: string;
  codecTag: string;
  url: string;
  isMagnet: boolean;
  isShortlink: boolean;
  savedMagnet: string | null;
}

export interface EpisodeGroup {
  title: string;
  episodeNumber: number | null;
  links: DownloadFormatLink[];
}

export interface ExternalTorrentItem {
  id: string;
  source: string;
  title: string;
  magnetUri: string;
  torrentUrl: string | null;
  viewUrl: string | null;
  infoHash: string;
  sizeLabel: string;
  seeders: number;
  leechers: number;
  downloads: number;
  ptStatus: string;
  isPtBr: boolean;
  isDubbed: boolean;
  isBatch: boolean;
  episodeNumber: number | null;
  rangeStart: number | null;
  rangeEnd: number | null;
  detectedSeason: number | null;
  codecTag: string;
  pubDate: string | null;
}

export interface UnifiedAnimeHub {
  media: CatalogMediaItem;
  malScore: string | null;
  malRank: number | null;
  sourcePt: string | null;
  durationMinutes: number | null;
  synonyms: string[];
  synopsisPtOrEn: string;
  synopsisPt: string;
  synopsisEn: string;
  synopsisIsPt: boolean;
  characters: CharacterCard[];
  relations: RelatedAnimeCard[];
  recommendations: CatalogMediaItem[];
  darkmahouSlug: string | null;
  darkmahouUrl: string | null;
  darkmahouEpisodes: EpisodeGroup[];
  nyaaTorrents: ExternalTorrentItem[];
  ptBrTorrentCount: number;
  localFolderPath: string;
  downloadedEpisodes: number[];
  missingEpisodes: number[];
  autoSyncEnabled: boolean;
  /** true = só AniList + pasta local; o resto chega por `anime-hub-sources`. */
  sourcesPending?: boolean;
}

export interface SeasonalAnime {
  anilistId: number;
  malId: number | null;
  malUrl: string | null;
  titleRomaji: string;
  titleEnglish: string | null;
  titleNative: string | null;
  coverUrl: string;
  bannerUrl: string | null;
  statusPt: string;
  rawStatus: string;
  totalEpisodes: number | null;
  nextEpisode: number | null;
  nextAiringAt: number | null;
  weekdayPt: string | null;
  airingTimeBrt: string | null;
  score: string | null;
  studio: string | null;
  genres: string[];
  format: string | null;
  season: string | null;
  seasonYear: number | null;
  synopsis: string | null;
  matchedSlug: string | null;
}

export interface AiringDayGroup {
  weekday: string;
  items: SeasonalAnime[];
}

export interface WallpaperItem {
  id: string;
  title: string;
  subtitle: string | null;
  imageUrl: string;
  coverUrl: string;
  malId: number | null;
  matchedSlug: string | null;
  score: string | null;
}

export interface BypassResult {
  inputUrl: string;
  magnetUri: string;
  displayName: string | null;
  fromCache: boolean;
  elapsedMs: number;
}

export interface ShortlinkProgressEvent {
  shortUrl: string;
  canonicalKey: string;
  linkId: string | null;
  step: number;
  totalSteps: number;
  remainingSeconds: number;
  status: string;
}

export interface ShortlinkResolvedEvent {
  shortUrl: string;
  canonicalKey: string;
  linkId: string | null;
  magnetUri: string;
  displayName: string | null;
}

export interface P2pDownloadItem {
  id: number;
  infoHash: string;
  name: string;
  animeTitle: string;
  episodeLabel: string | null;
  episodeNumber: number | null;
  coverUrl: string | null;
  outputFolder: string;
  state:
    | "initializing"
    | "downloading"
    | "queued"
    | "completed"
    | "paused"
    | "error"
    | string;
  queuePosition: number | null;
  progressPercent: number;
  progressBytes: number;
  totalBytes: number;
  downloadSpeedBps: number;
  uploadSpeedBps: number;
  peersConnected: number;
  peersSeen: number;
  etaLabel: string | null;
  errorMessage: string | null;
  addedAt: string;
  finished: boolean;
  /** Quando terminou nesta instalação (RFC 3339); null = desconhecido. */
  completedAt: string | null;
}

export interface AnimeHubSourcesEvent {
  requestKey: string;
  hub: UnifiedAnimeHub;
}

export interface P2pDownloadCompletedEvent {
  items: P2pDownloadItem[];
}

export interface P2pSessionSnapshot {
  defaultDownloadDir: string;
  activeCount: number;
  queuedCount: number;
  completedCount: number;
  totalDownloadBps: number;
  totalUploadBps: number;
  items: P2pDownloadItem[];
}

export interface BatchEnqueueResult {
  animeTitle: string;
  targetFolder: string;
  queuedCount: number;
  skippedExistingCount: number;
  episodes: string[];
}

export interface LocalLibraryFolderItem {
  ruleKey: string;
  folderName: string;
  folderPath: string;
  anilistId: number | null;
  malId: number | null;
  displayTitle: string;
  coverUrl: string | null;
  statusPt: string;
  statusEn: string;
  isReleasing: boolean;
  expectedAiredEpisodes: number | null;
  totalEpisodes: number | null;
  downloadedEpisodes: number[];
  missingEpisodes: number[];
  autoSyncEnabled: boolean;
}

export interface AutoSyncRule {
  key: string;
  anilistId: number | null;
  malId: number | null;
  animeTitle: string;
  coverUrl: string | null;
  folderPath: string;
  darkmahouSlug: string | null;
  enabled: boolean;
  lastCheckedAt: string | null;
}

export interface AutoSyncRunSummary {
  checkedFolders: number;
  queuedEpisodes: number;
  updatedAnimes: string[];
}

export interface CinemaMediaItem {
  imdbId: string;
  imdbUrl: string;
  mediaType: "movie" | "series" | string;
  titlePt: string;
  titleOriginal: string;
  year: string | null;
  runtime: string | null;
  imdbRating: string | null;
  voteCount: number | null;
  metascore: number | null;
  posterUrl: string;
  backdropUrl: string | null;
  logoUrl: string | null;
  synopsis: string | null;
  genres: string[];
  director: string | null;
  trailerUrl: string | null;
  sourceSite?: string | null;
  sourcePageUrl?: string | null;
  uploadBadge?: string | null;
  uploadSeason?: number | null;
  releaseDateIso?: string | null;
  releaseDatePt?: string | null;
  releaseDateEn?: string | null;
  isUnreleased?: boolean;
}

export interface CinemaCatalogResponse {
  feed: string;
  title: string;
  subtitle: string;
  heroItems: CinemaMediaItem[];
  items: CinemaMediaItem[];
  page?: number;
  hasNextPage?: boolean;
}

export interface CinemaCastMember {
  id: string;
  name: string;
  role: string;
  imageUrl: string | null;
}

export interface CinemaReviewItem {
  author: string;
  rating: number | null;
  summary: string;
  text: string;
  date: string | null;
}

export interface CinemaSeriesEpisode {
  season: number;
  episode: number;
  title: string;
  overview: string | null;
  released: string | null;
  thumbnail: string | null;
}

export interface CinemaTorrentItem {
  id: string;
  source: string;
  title: string;
  magnetUri: string;
  infoHash: string;
  sizeLabel: string;
  seeders: number;
  qualityTier: "excellent" | "good" | "cam" | string;
  qualityLabel: string;
  qualityBadgePt: string;
  qualityBadgeEn: string;
  isCamOrLowQuality: boolean;
  audioKind: "dual" | "dubbed" | "subbed" | "original" | string;
  audioLabelPt: string;
  audioLabelEn: string;
  isDubbedOrDual: boolean;
  needsExternalSubtitle: boolean;
  codecTag: string;
  detectedSeason: number | null;
  detectedEpisode: number | null;
  isSeasonPack: boolean;
  seasonBadgePt: string | null;
  seasonBadgeEn: string | null;
  pageUrl: string | null;
}

export interface CinemaRelatedTitle {
  relationPt: string;
  relationEn: string;
  media: CinemaMediaItem;
}

export interface CinemaMetaDetail {
  media: CinemaMediaItem;
  synopsisPt: string;
  synopsisEn: string;
  awards: string | null;
  country: string | null;
  cast: CinemaCastMember[];
  reviews: CinemaReviewItem[];
  sequels: CinemaRelatedTitle[];
  stills: string[];
  episodes: CinemaSeriesEpisode[];
  seasons: number[];
  nextEpisodeLabelPt?: string | null;
  nextEpisodeLabelEn?: string | null;
  nextEpisodeDateIso?: string | null;
  releaseDatePt?: string | null;
  releaseDateEn?: string | null;
  isUnreleased?: boolean;
}

export interface CinemaScheduleItem {
  media: CinemaMediaItem;
  dateIso: string;
  dateLabelPt: string;
  dateLabelEn: string;
  countdownPt: string;
  countdownEn: string;
  episodeBadgePt: string | null;
  episodeBadgeEn: string | null;
  episodeTitle: string | null;
}

export interface CinemaScheduleResponse {
  upcomingSeries: CinemaScheduleItem[];
  upcomingMovies: CinemaScheduleItem[];
}

export interface SeriesFolderStatus {
  imdbId: string;
  title: string;
  titleOriginal: string;
  posterUrl: string | null;
  folderPath: string;
  folderExists: boolean;
  season: number;
  downloadedEpisodes: number[];
  airedEpisodes: number[];
  missingEpisodes: number[];
  nextEpisodeLabelPt: string | null;
  nextEpisodeLabelEn: string | null;
  autoSyncEnabled: boolean;
  autoSubtitlePtbr: boolean;
}

export interface SeriesBatchResult {
  title: string;
  season: number;
  targetFolder: string;
  queuedCount: number;
  skippedExistingCount: number;
  subtitlesDownloaded: number;
}

export interface SeriesAutoSyncRule {
  imdbId: string;
  title: string;
  titleOriginal: string;
  posterUrl: string | null;
  folderPath: string;
  season: number;
  autoSubtitlePtbr: boolean;
  enabled: boolean;
  lastCheckedAt: string | null;
}

export interface SeriesAutoSyncSummary {
  checkedSeries: number;
  queuedEpisodes: number;
  updatedSeries: string[];
}

export interface CinemaTorrentsSummary {
  torrents: CinemaTorrentItem[];
  hasGoodQuality: boolean;
  hasOnlyCam: boolean;
  hasPtbrAudio: boolean;
  qualitySummaryPt: string;
  qualitySummaryEn: string;
}

export interface CinemaHubDetail {
  media: CinemaMediaItem;
  synopsisPt: string;
  synopsisEn: string;
  awards: string | null;
  country: string | null;
  cast: CinemaCastMember[];
  reviews: CinemaReviewItem[];
  sequels: CinemaRelatedTitle[];
  stills: string[];
  episodes: CinemaSeriesEpisode[];
  seasons: number[];
  torrents: CinemaTorrentItem[];
  hasGoodQuality: boolean;
  hasOnlyCam: boolean;
  hasPtbrAudio: boolean;
  qualitySummaryPt: string;
  qualitySummaryEn: string;
}

export interface DownloadedSubtitleResult {
  savedPath: string;
  fileName: string;
  lang: string;
  sourceRelease: string;
}

export interface CinemaDownloadResult {
  download: P2pDownloadItem;
  subtitle: DownloadedSubtitleResult | null;
}

// =============================================================================
// MANGA / MANHWA / MANHUA + READER + CBZ + AI SPEECH-BUBBLE OCR TRANSLATOR
// =============================================================================

export interface MangaMediaItem {
  id: string;
  anilistId: number | null;
  malId: number | null;
  title: string;
  titleEnglish: string | null;
  titleNative: string | null;
  coverUrl: string;
  bannerUrl: string | null;
  synopsis: string | null;
  score: string | null;
  country: string; // "JP" | "KR" | "CN"
  kindLabelPt: string;
  kindLabelEn: string;
  statusPt: string;
  statusEn: string;
  rawStatus: string;
  totalChapters: number | null;
  genres: string[];
  author: string | null;
  sourceHint: string | null;
  sourceUrl: string | null;
}

export interface MangaCatalogResponse {
  feed: string;
  title: string;
  subtitle: string;
  heroItems: MangaMediaItem[];
  items: MangaMediaItem[];
  page: number;
  hasNextPage: boolean;
}

export interface MangaChapterItem {
  id: string;
  sourceId: string;
  sourceName: string;
  title: string;
  chapterNumber: number | null;
  unitKey: string;
  url: string;
  dateLabel: string | null;
}

export interface MangaSourceListing {
  sourceId: string;
  sourceName: string;
  priority: number;
  mangaUrl: string;
  matchedTitle: string;
  chapterCount: number;
  chapters: MangaChapterItem[];
}

export interface MangaHubDetail {
  media: MangaMediaItem;
  synopsisPt: string;
  synopsisEn: string;
  synonyms: string[];
  recommendations: MangaMediaItem[];
  sources: MangaSourceListing[];
  activeSourceId: string | null;
}

export interface MangaChapterPage {
  index: number;
  imageUrl: string;
  referer: string;
}

export interface MangaChapterPagesResponse {
  chapterUrl: string;
  sourceId: string;
  referer: string;
  pages: MangaChapterPage[];
}

export interface CbzDownloadResult {
  savedPath: string;
  fileName: string;
  pageCount: number;
  sizeBytes: number;
}

export interface MangaScheduleUpdateItem {
  entryKey: string;
  title: string;
  coverUrl: string;
  statusPt: string;
  statusEn: string;
  rawStatus: string;
  sourceName: string | null;
  sourceUrl: string | null;
  anilistId: number | null;
  genres: string[];
  readCount: number;
  totalChapters: number | null;
  latestChapterLabel: string | null;
  newChaptersCount: number;
  isFavorite: boolean;
}

export interface MangaSchedulePageResponse {
  items: MangaScheduleUpdateItem[];
  totalMatched: number;
  totalSavedMangas: number;
  page: number;
  perPage: number;
  hasNextPage: boolean;
}

export interface MediaDownloadDirs {
  animeDir: string;
  cinemaDir: string;
  mangaDir: string;
}

export interface CoverCacheStats {
  cachedFiles: number;
  totalBytes: number;
  cacheDir: string;
}

export interface CbzDownloadJob {
  jobId: string;
  mangaTitle: string;
  coverUrl: string | null;
  sourceId: string;
  targetFolder: string;
  totalChapters: number;
  completedChapters: number;
  failedChapters: number;
  skippedExisting: number;
  currentChapterTitle: string | null;
  downloadedBytes: number;
  state: "downloading" | "completed" | "cancelled" | "error" | string;
  errorMessage: string | null;
  startedAt: string;
  finishedAt: string | null;
}

export interface OfflineCbzChapter {
  title: string;
  chapterNumber: number | null;
  unitKey: string;
  cbzPath: string;
  fileName: string;
  sizeBytes: number;
  pageCount: number;
}

export interface OfflineMangaFolder {
  mangaTitle: string;
  folderPath: string;
  coverUrl: string | null;
  chapterCount: number;
  totalSizeBytes: number;
  chapters: OfflineCbzChapter[];
}

export interface BatchCbzChapterReq {
  title: string;
  chapterNumber: number | null;
  unitKey: string;
  sourceId: string;
  url: string;
}

export interface MobileSyncStatus {
  running: boolean;
  hostIp: string;
  port: number;
  baseUrl: string;
  pairingPin: string;
  authTokenPreview: string;
  protocolVersion: number;
  pairingPayloadJson: string;
  lastMobileSyncAt: string | null;
  lastMobileDevice: string | null;
}

export interface TranslatedSpeechBubble {
  id: number;
  x: number;
  y: number;
  width: number;
  height: number;
  originalText: string;
  translatedText: string;
  bgHex: string;
  textHex: string;
  isDarkBox: boolean;
  /** Apaga o texto original; desenhado em x/y/width/height. */
  patchDataUrl?: string | null;
  /** Texto sobre o desenho: placa escura semitransparente no lugar do remendo. */
  plate?: boolean;
  /** Onde diagramar o português [x, y, largura, altura]; sem isso vale x/y/width/height. */
  textRect?: [number, number, number, number] | null;
}

export interface MangaPageTranslationResult {
  imageUrl: string;
  imageWidth: number;
  imageHeight: number;
  engineLabel: string;
  elapsedMs: number;
  bubbles: TranslatedSpeechBubble[];
}

export interface OcrEngineStatus {
  modelsReady: boolean;
  modelsDir: string;
  detectionBytes: number;
  recognitionBytes: number;
}

// =============================================================================
// UNIFIED FAVORITES, CUSTOM LISTS, WATCH/READ TRACKER, MIHON & CLOUD SYNC
// =============================================================================

export type LibraryMediaKind = "anime" | "movie" | "series" | "manga";
export type WatchStatus =
  | "watching"
  | "completed"
  | "plan_to"
  | "on_hold"
  | "dropped";

export interface CustomList {
  id: string;
  name: string;
  icon: string;
  color: string;
  system: boolean;
  createdAt: string;
}

export interface LibraryEntry {
  entryKey: string;
  mediaKind: LibraryMediaKind | string;
  title: string;
  titleAlt: string | null;
  aliases?: string[];
  coverUrl: string;
  year: string | null;
  score: string | null;
  genres: string[];
  author: string | null;
  anilistId: number | null;
  malId: number | null;
  imdbId: string | null;
  sourceName: string | null;
  sourceUrl: string | null;
  isFavorite: boolean;
  watchStatus: WatchStatus | string;
  listIds: string[];
  userRating: number | null;
  notes: string | null;
  completedUnits: string[];
  totalUnits: number | null;
  lastUnitNumber: number | null;
  lastUnitLabel: string | null;
  updatedAt: string;
}

export interface UpsertEntryInput {
  entryKey: string;
  mediaKind: LibraryMediaKind | string;
  title: string;
  titleAlt?: string | null;
  aliases?: string[] | null;
  coverUrl: string;
  year?: string | null;
  score?: string | null;
  genres?: string[] | null;
  author?: string | null;
  anilistId?: number | null;
  malId?: number | null;
  imdbId?: string | null;
  sourceName?: string | null;
  sourceUrl?: string | null;
  isFavorite?: boolean | null;
  watchStatus?: WatchStatus | string | null;
  listIds?: string[] | null;
  userRating?: number | null;
  notes?: string | null;
  totalUnits?: number | null;
}

export interface LibrarySettings {
  autoSaveProgress: boolean;
  livingCoversEnabled: boolean;
  ocrAutoTranslateScroll: boolean;
  translatorProvider: "builtin" | "gemini" | "openai_compatible" | string;
  translatorApiKey: string | null;
  translatorEndpoint: string | null;
  translatorModel: string | null;
  /** "lens" (Google Lens, padrão) ou "local" (OCR offline). */
  ocrEngine?: "lens" | "local" | string;
}

export interface LibraryStatsSummary {
  totalEntries: number;
  totalFavorites: number;
  animeCount: number;
  movieCount: number;
  seriesCount: number;
  mangaCount: number;
  completedCount: number;
  totalUnitsCompleted: number;
  customListsCount: number;
  cloudAccountsCount: number;
  lastUpdatedAt: string;
}

export interface LibraryPageResponse {
  items: LibraryEntry[];
  totalMatched: number;
  page: number;
  hasNextPage: boolean;
  stats: LibraryStatsSummary;
}

export interface MihonImportReport {
  importedCount: number;
  updatedCount: number;
  categoriesCreated: number;
  totalReadChaptersImported: number;
  onlyFavorites: boolean;
}

export interface CoverRepairReport {
  checked: number;
  repaired: number;
  alreadyOfficial: number;
  remainingUnmatched: number;
}

export interface BackupRestoreResult {
  added: number;
  updated: number;
  stats: LibraryStatsSummary;
}

export interface CloudAccountConfig {
  id: string;
  provider: string;
  displayName: string;
  accountEmail: string | null;
  clientId: string | null;
  clientSecret?: string | null;
  accessToken: string | null;
  refreshToken: string | null;
  webdavUrl: string | null;
  username: string | null;
  password: string | null;
  localSyncPath: string | null;
  lastSyncedAt: string | null;
  lastUsedBytes: number | null;
  lastTotalBytes: number | null;
  lastFreeBytes: number | null;
}

export interface LibraryStateSnapshot {
  customLists: CustomList[];
  settings: LibrarySettings;
  stats: LibraryStatsSummary;
  cloudAccounts: CloudAccountConfig[];
}

export interface CloudProviderCatalogItem {
  id: string;
  name: string;
  freeTier: string;
  authMode: string;
  category: "zero_api" | "app_password" | "oauth_api" | string;
  needsApiPt: string;
  needsApiEn: string;
  setupUrl: string | null;
  setupStepsPt: string[];
  setupStepsEn: string[];
  quotaCheckSupported: boolean;
  notesPt: string;
  notesEn: string;
}

export interface CloudQuotaStatus {
  accountId: string;
  provider: string;
  accountEmail: string | null;
  usedBytes: number;
  totalBytes: number;
  freeBytes: number;
  hasEnoughSpace: boolean;
  requiredBytes: number;
  backupExistsInCloud: boolean;
  checkedAt: string;
}

export interface CloudSyncResult {
  accountId: string;
  provider: string;
  uploadedBytes: number;
  freeBytesAfter: number | null;
  remoteLocation: string;
  syncedAt: string;
}

export interface DetectedLocalCloudFolder {
  provider: string;
  label: string;
  path: string;
  freeTier: string;
}

export type { AppLanguage };
