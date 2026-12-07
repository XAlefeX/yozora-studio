import { memo, useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  BookmarkCheck,
  BookOpen,
  ChevronLeft,
  ChevronRight,
  FolderOpen,
  HardDrive,
  Heart,
  RefreshCw,
  Sparkles,
  Star,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { api, toCachedCoverUrl } from "../lib/tauri";
import type {
  LibraryEntry,
  MangaFeedKind,
  MangaMediaItem,
  OfflineMangaFolder,
} from "../types/anime";
import { LivingCover } from "./LivingCover";
import { PaginationBar } from "./PaginationBar";

const MANGA_GENRES = [
  { value: "Todos", pt: "Todos os gêneros e temas", en: "All genres & themes" },
  { value: "Action", pt: "Ação", en: "Action" },
  { value: "Adventure", pt: "Aventura", en: "Adventure" },
  { value: "Fantasy", pt: "Fantasia", en: "Fantasy" },
  { value: "Martial Arts", pt: "Artes Marciais / Murim", en: "Martial Arts / Murim" },
  { value: "Isekai", pt: "Isekai (Outro Mundo)", en: "Isekai" },
  { value: "Reincarnation", pt: "Reencarnação / Regressão", en: "Reincarnation" },
  { value: "Cultivation", pt: "Cultivo / Xianxia", en: "Cultivation" },
  { value: "Dungeon", pt: "Dungeon / Torres", en: "Dungeon / Tower" },
  { value: "Video Games", pt: "Sistema / LitRPG / Jogos", en: "System / LitRPG / Games" },
  { value: "Magic", pt: "Magia", en: "Magic" },
  { value: "Demons", pt: "Demônios", en: "Demons" },
  { value: "Romance", pt: "Romance", en: "Romance" },
  { value: "Drama", pt: "Drama", en: "Drama" },
  { value: "Comedy", pt: "Comédia", en: "Comedy" },
  { value: "Supernatural", pt: "Sobrenatural", en: "Supernatural" },
  { value: "Mystery", pt: "Mistério", en: "Mystery" },
  { value: "Thriller", pt: "Suspense", en: "Thriller" },
  { value: "Sci-Fi", pt: "Ficção Científica", en: "Sci-Fi" },
  { value: "Psychological", pt: "Psicológico", en: "Psychological" },
  { value: "Horror", pt: "Terror", en: "Horror" },
  { value: "Historical", pt: "Histórico", en: "Historical" },
  { value: "School", pt: "Vida Escolar", en: "School Life" },
  { value: "Slice of Life", pt: "Cotidiano", en: "Slice of Life" },
  { value: "Sports", pt: "Esportes", en: "Sports" },
  { value: "Tragedy", pt: "Tragédia", en: "Tragedy" },
  { value: "Villainess", pt: "Vilã / Nobreza", en: "Villainess" },
  { value: "Time Manipulation", pt: "Viagem no Tempo", en: "Time Travel" },
  { value: "Harem", pt: "Harém", en: "Harem" },
  { value: "Mecha", pt: "Mecha", en: "Mecha" },
  { value: "Military", pt: "Militar / Guerra", en: "Military" },
  { value: "Vampire", pt: "Vampiro", en: "Vampire" },
  { value: "Shounen", pt: "Shounen", en: "Shounen" },
  { value: "Seinen", pt: "Seinen", en: "Seinen" },
  { value: "Shoujo", pt: "Shoujo", en: "Shoujo" },
  { value: "Josei", pt: "Josei", en: "Josei" },
  { value: "Ecchi", pt: "Ecchi", en: "Ecchi" },
];

const MANGA_STATUSES = [
  { value: "ALL", pt: "Todos os status", en: "All statuses" },
  { value: "RELEASING", pt: "Em lançamento", en: "Ongoing" },
  { value: "FINISHED", pt: "Completo", en: "Completed" },
  { value: "HIATUS", pt: "Em Hiato", en: "On Hiatus" },
  { value: "NOT_YET_RELEASED", pt: "Em breve", en: "Upcoming" },
  { value: "CANCELLED", pt: "Cancelado", en: "Cancelled" },
];

export interface MangaLibraryLookup {
  byNormTitle: Map<string, LibraryEntry>;
  byAnilistId: Map<number, LibraryEntry>;
  byMalId: Map<number, LibraryEntry>;
  bySlug: Map<string, LibraryEntry>;
}

export function extractMangaSlugLookup(url: string | null | undefined): string | null {
  if (!url) return null;
  const cleaned = url.trim().replace(/\/+$/, "");
  const seg = cleaned.split("/").pop()?.toLowerCase() ?? "";
  const stripped = seg
    .replace(/-mg[1-9]$/i, "")
    .replace(/-eng-li$/i, "")
    .replace(/[-_]+/g, " ");
  const norm = normalizeMangaLookup(stripped);
  return norm.length >= 3 ? norm : null;
}

export function stripMangaTagsForLookup(title: string): string {
  return title
    .replace(/\([^)]*\)/g, " ")
    .replace(/\[[^\]]*\]/g, " ")
    .trim();
}

export function isOfficialHdCoverUrl(url: string | null | undefined): boolean {
  if (!url) return false;
  const low = url.toLowerCase();
  return (
    low.includes("s4.anilist.co") ||
    low.includes("cdn.mangaupdates.com") ||
    low.includes("media.kitsu.") ||
    low.includes("cdn.myanimelist.net")
  );
}

export function buildMangaLibraryLookup(entries: LibraryEntry[]): MangaLibraryLookup {
  const byNormTitle = new Map<string, LibraryEntry>();
  const byAnilistId = new Map<number, LibraryEntry>();
  const byMalId = new Map<number, LibraryEntry>();
  const bySlug = new Map<string, LibraryEntry>();

  const registerTitle = (raw: string | null | undefined, entry: LibraryEntry) => {
    if (!raw) return;
    const norm = normalizeMangaLookup(raw);
    if (norm.length >= 2 && !byNormTitle.has(norm)) {
      byNormTitle.set(norm, entry);
    }
    const stripped = normalizeMangaLookup(stripMangaTagsForLookup(raw));
    if (stripped.length >= 2 && !byNormTitle.has(stripped)) {
      byNormTitle.set(stripped, entry);
    }
  };

  for (const e of entries) {
    registerTitle(e.title, e);
    registerTitle(e.titleAlt, e);
    for (const al of e.aliases ?? []) {
      registerTitle(al, e);
    }
    if (e.anilistId && e.anilistId > 0) {
      byAnilistId.set(e.anilistId, e);
    }
    if (e.malId && e.malId > 0) {
      byMalId.set(e.malId, e);
    }
    const slug = extractMangaSlugLookup(e.sourceUrl);
    if (slug) {
      bySlug.set(slug, e);
    }
  }
  return { byNormTitle, byAnilistId, byMalId, bySlug };
}

export function findTrackedManga(
  item: Pick<
    MangaMediaItem,
    "title" | "titleEnglish" | "titleNative" | "anilistId" | "malId" | "sourceUrl"
  >,
  lookup: MangaLibraryLookup,
): LibraryEntry | undefined {
  if (item.anilistId && item.anilistId > 0) {
    const byAl = lookup.byAnilistId.get(item.anilistId);
    if (byAl) return byAl;
  }
  if (item.malId && item.malId > 0) {
    const byMal = lookup.byMalId.get(item.malId);
    if (byMal) return byMal;
  }
  const slug = extractMangaSlugLookup(item.sourceUrl);
  if (slug) {
    const bySl = lookup.bySlug.get(slug);
    if (bySl) return bySl;
  }
  for (const cand of [item.title, item.titleEnglish, item.titleNative]) {
    if (!cand) continue;
    const exact = lookup.byNormTitle.get(normalizeMangaLookup(cand));
    if (exact) return exact;
    const stripped = lookup.byNormTitle.get(
      normalizeMangaLookup(stripMangaTagsForLookup(cand)),
    );
    if (stripped) return stripped;
  }
  return undefined;
}

interface MangaViewProps {
  lang: AppLanguage;
  feed: MangaFeedKind;
  onChangeFeed: (feed: MangaFeedKind) => void;
  genre: string;
  onChangeGenre: (genre: string) => void;
  statusFilter: string;
  onChangeStatusFilter: (status: string) => void;
  searchActive: boolean;
  onClearSearch: () => void;
  catalogTitle: string;
  catalogSubtitle: string;
  heroItems: MangaMediaItem[];
  items: MangaMediaItem[];
  page: number;
  hasNextPage: boolean;
  onChangePage: (page: number) => void;
  loading: boolean;
  error: string | null;
  livingCovers: boolean;
  libraryLookup: MangaLibraryLookup;
  offlineMangas?: OfflineMangaFolder[];
  onOpenOfflineManga?: (folder: OfflineMangaFolder) => void;
  onOpenLocalCbzFile?: () => void;
  onChooseMangaFolder?: () => void;
  onRefresh: () => void;
  onSelectManga: (item: MangaMediaItem) => void;
}

export function normalizeMangaLookup(title: string): string {
  return title
    .toLowerCase()
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

export function MangaView({
  lang,
  feed,
  onChangeFeed,
  genre,
  onChangeGenre,
  statusFilter,
  onChangeStatusFilter,
  searchActive,
  onClearSearch,
  catalogTitle,
  catalogSubtitle,
  heroItems,
  items,
  page,
  hasNextPage,
  onChangePage,
  loading,
  error,
  livingCovers,
  libraryLookup,
  offlineMangas = [],
  onOpenOfflineManga,
  onOpenLocalCbzFile,
  onChooseMangaFolder,
  onRefresh,
  onSelectManga,
}: MangaViewProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";
  const [heroIdx, setHeroIdx] = useState(0);
  const [heroPaused, setHeroPaused] = useState(false);

  const offlineByNormTitle = useMemo(() => {
    const map = new Map<string, OfflineMangaFolder>();
    for (const f of offlineMangas) {
      map.set(normalizeMangaLookup(f.mangaTitle), f);
    }
    return map;
  }, [offlineMangas]);

  useEffect(() => {
    setHeroIdx(0);
  }, [heroItems.length]);

  useEffect(() => {
    if (heroItems.length <= 1 || heroPaused) return;
    const id = window.setInterval(() => {
      setHeroIdx((prev) => (prev + 1) % heroItems.length);
    }, 8000);
    return () => window.clearInterval(id);
  }, [heroItems.length, heroPaused]);

  const feedTabs: Array<{ id: MangaFeedKind; label: string }> = [
    { id: "latest_chapters", label: t.mangaFeedLatest },
    { id: "top_today", label: t.mangaFeedTopToday },
    { id: "top_week", label: t.mangaFeedTopWeek },
    { id: "top_month", label: t.mangaFeedTopMonth },
    { id: "new_releases", label: t.mangaFeedNewReleases },
    { id: "manhwa", label: t.mangaFeedManhwa },
    { id: "manhua", label: t.mangaFeedManhua },
    { id: "manga_jp", label: t.mangaFeedJapan },
    { id: "top_rated", label: t.mangaFeedTop },
    { id: "popular", label: t.mangaFeedPopular },
  ];

  const activeHero =
    heroItems.length > 0 ? heroItems[heroIdx % heroItems.length] : null;

  return (
    <div className="space-y-7">
      {/* Manga / Manhwa Spotlight Hero */}
      {!searchActive && activeHero && (
        <section
          aria-label={t.featuredBadge}
          data-dark-surface="true"
          onMouseEnter={() => setHeroPaused(true)}
          onMouseLeave={() => setHeroPaused(false)}
          className="relative overflow-hidden rounded-2xl border border-[#10B981]/25 bg-[#090D18]/85 shadow-2xl"
        >
          <AnimatePresence mode="wait">
            <motion.div
              key={activeHero.id}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.45 }}
              className="relative min-h-[340px] sm:min-h-[380px]"
            >
              <img
                src={
                  toCachedCoverUrl(activeHero.bannerUrl || activeHero.coverUrl, {
                    title: activeHero.title,
                    kind: "manga",
                  }) || activeHero.coverUrl
                }
                alt=""
                referrerPolicy="no-referrer"
                className={`absolute inset-0 h-full w-full object-cover object-center ${
                  livingCovers ? "living-cover-img living-motion-pan" : ""
                }`}
              />
              <div className="absolute inset-0 bg-gradient-to-r from-[#060912] via-[#060912]/85 to-[#060912]/25" />
              <div className="absolute inset-0 bg-gradient-to-t from-[#060912] via-transparent to-transparent" />

              <div className="relative z-10 flex h-full flex-col justify-end p-6 sm:p-9 lg:max-w-3xl">
                <div className="mb-3 flex flex-wrap items-center gap-2">
                  <span className="inline-flex items-center gap-1 rounded-md bg-[#10B981] px-2.5 py-0.5 font-display text-xs font-bold text-[#06120E]">
                    <Sparkles className="h-3 w-3" />
                    {pt ? activeHero.kindLabelPt : activeHero.kindLabelEn}
                  </span>
                  {activeHero.score && (
                    <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-black/60 px-2 py-0.5 font-mono text-xs font-bold text-[#FBBF24]">
                      <Star className="h-3 w-3 fill-[#FBBF24]" />
                      {activeHero.score}
                    </span>
                  )}
                  <span className="rounded-md border border-white/15 bg-black/50 px-2 py-0.5 text-xs font-medium text-[#D5DCF0]">
                    {pt ? activeHero.statusPt : activeHero.statusEn}
                  </span>
                  <span className="rounded-md border border-[#10B981]/30 bg-[#10B981]/15 px-2 py-0.5 text-[11px] font-semibold text-[#6EE7B7]">
                    {pt ? "IA Tradutor de Balões PT-BR" : "AI Speech-Bubble Translator"}
                  </span>
                </div>

                <h2 className="font-display text-2xl font-extrabold tracking-tight text-white sm:text-4xl">
                  {activeHero.title}
                </h2>
                {activeHero.titleNative && (
                  <p className="mt-1 font-jp text-xs text-[#9DA6C2]">
                    {activeHero.titleNative}
                  </p>
                )}

                {activeHero.synopsis && (
                  <p className="mt-3 line-clamp-3 max-w-2xl text-sm leading-relaxed text-[#D5DCF0]">
                    {activeHero.synopsis}
                  </p>
                )}

                <div className="mt-5 flex flex-wrap items-center gap-3">
                  <button
                    type="button"
                    onClick={() => onSelectManga(activeHero)}
                    className="inline-flex h-11 cursor-pointer items-center gap-2 rounded-xl bg-gradient-to-r from-[#10B981] to-[#34D399] px-5 font-display text-sm font-bold text-[#06120E] shadow-lg shadow-[#10B981]/25 transition-transform hover:brightness-105 active:scale-[0.98]"
                  >
                    <BookOpen className="h-4 w-4" strokeWidth={2.3} />
                    <span>{t.mangaReadNow}</span>
                  </button>
                  <span className="text-xs font-medium text-[#9DA6C2]">
                    {t.mangaSourcesPriority}
                  </span>
                </div>
              </div>
            </motion.div>
          </AnimatePresence>

          {heroItems.length > 1 && (
            <div className="absolute right-4 bottom-4 z-20 flex items-center gap-1.5">
              <button
                type="button"
                aria-label={pt ? "Anterior" : "Previous"}
                onClick={() =>
                  setHeroIdx(
                    (prev) => (prev - 1 + heroItems.length) % heroItems.length,
                  )
                }
                className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-black/60 text-white hover:bg-white/15"
              >
                <ChevronLeft className="h-4 w-4" />
              </button>
              <button
                type="button"
                aria-label={pt ? "Próximo" : "Next"}
                onClick={() =>
                  setHeroIdx((prev) => (prev + 1) % heroItems.length)
                }
                className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-black/60 text-white hover:bg-white/15"
              >
                <ChevronRight className="h-4 w-4" />
              </button>
            </div>
          )}
        </section>
      )}

      {/* Main Catalog Stage */}
      <section className="yozora-stage rounded-2xl p-5 sm:p-7">
        <div className="flex flex-wrap items-end justify-between gap-4 border-b border-white/[0.1] pb-5">
          <div>
            <div className="flex items-center gap-2.5">
              <h1 className="font-display text-2xl font-bold tracking-tight text-white">
                {catalogTitle}
              </h1>
              <span className="rounded-md border border-[#10B981]/35 bg-[#10B981]/15 px-2 py-0.5 font-mono text-xs font-semibold text-[#6EE7B7]">
                {t.titlesCount(items.length)}
              </span>
            </div>
            <p className="mt-1 text-xs text-[#9DA6C2]">{catalogSubtitle}</p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {searchActive && (
              <button
                type="button"
                onClick={onClearSearch}
                className="h-9 cursor-pointer rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-semibold text-white hover:bg-white/[0.12]"
              >
                {t.clearSearch}
              </button>
            )}

            <select
              value={statusFilter}
              onChange={(e) => onChangeStatusFilter(e.target.value)}
              className="h-9 cursor-pointer rounded-lg border border-white/15 bg-[#0B1020] px-3 text-xs font-semibold text-[#E2E6F3]"
            >
              {MANGA_STATUSES.map((s) => (
                <option key={s.value} value={s.value}>
                  {pt ? s.pt : s.en}
                </option>
              ))}
            </select>

            <select
              value={genre}
              onChange={(e) => onChangeGenre(e.target.value)}
              className="h-9 cursor-pointer rounded-lg border border-white/15 bg-[#0B1020] px-3 text-xs font-semibold text-[#E2E6F3]"
            >
              {MANGA_GENRES.map((g) => (
                <option key={g.value} value={g.value}>
                  {pt ? g.pt : g.en}
                </option>
              ))}
            </select>

            {onOpenLocalCbzFile && (
              <button
                type="button"
                onClick={onOpenLocalCbzFile}
                className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-[#10B981]/35 bg-[#10B981]/12 px-3 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/22"
              >
                <BookOpen className="h-3.5 w-3.5" />
                <span>{pt ? "Abrir .CBZ" : "Open .CBZ"}</span>
              </button>
            )}

            {onChooseMangaFolder && (
              <button
                type="button"
                onClick={onChooseMangaFolder}
                className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-[#0B1020] px-3 text-xs font-semibold text-[#E2E6F3] hover:border-[#10B981]/50 hover:text-white"
              >
                <FolderOpen className="h-3.5 w-3.5 text-[#10B981]" />
                <span>{pt ? "Pasta Mangás" : "Manga Folder"}</span>
              </button>
            )}

            <button
              type="button"
              onClick={onRefresh}
              disabled={loading}
              className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-[#0B1020] px-3 text-xs font-semibold text-[#E2E6F3] hover:border-[#10B981]/50 hover:text-white disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`}
              />
              <span>{pt ? "Atualizar" : "Refresh"}</span>
            </button>
          </div>
        </div>

        {/* Feed Pills */}
        {!searchActive && (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            {feedTabs.map((tab) => {
              const active = feed === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => onChangeFeed(tab.id)}
                  className={`anime-tab-chip h-9 cursor-pointer px-3.5 font-display text-xs font-bold transition-colors ${
                    active
                      ? "bg-[#10B981] text-[#06120E]"
                      : "bg-[#0D1325]/90 text-[#C5CBE0] ring-1 ring-white/10 hover:text-white"
                  }`}
                >
                  {tab.label}
                </button>
              );
            })}
          </div>
        )}

        {/* Quick Offline CBZ Shelf detected automatically from Manga folder */}
        {!searchActive && offlineMangas.length > 0 && onOpenOfflineManga && (
          <div className="mt-4 rounded-xl border border-[#10B981]/30 bg-[#081512]/80 p-3.5">
            <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-bold text-[#6EE7B7]">
                <HardDrive className="h-4 w-4" />
                <span>
                  {pt
                    ? `Prontos para Leitura Offline (.CBZ detectados na pasta: ${offlineMangas.length})`
                    : `Ready for Offline Reading (.CBZ detected on disk: ${offlineMangas.length})`}
                </span>
              </div>
              <span className="text-[11px] text-[#9DA6C2]">
                {pt
                  ? "Clique para abrir direto no leitor com Tradutor IA"
                  : "Click to read offline with AI translator"}
              </span>
            </div>
            <div className="flex gap-2.5 overflow-x-auto pb-1">
              {offlineMangas.slice(0, 14).map((folder) => (
                <button
                  key={folder.folderPath}
                  type="button"
                  onClick={() => onOpenOfflineManga(folder)}
                  className="flex shrink-0 cursor-pointer items-center gap-2.5 rounded-lg border border-white/10 bg-[#0B1220] px-3 py-2 text-left transition-colors hover:border-[#10B981]"
                >
                  <BookOpen className="h-4 w-4 shrink-0 text-[#10B981]" />
                  <div className="max-w-[200px]">
                    <div className="truncate text-xs font-bold text-white">
                      {folder.mangaTitle}
                    </div>
                    <div className="font-mono text-[10.5px] text-[#6EE7B7]">
                      {folder.chapterCount} CBZ Offline
                    </div>
                  </div>
                </button>
              ))}
            </div>
          </div>
        )}

        {error && (
          <div className="mt-5 rounded-xl border border-red-500/35 bg-red-500/10 p-4 text-sm text-red-200">
            {error}
          </div>
        )}

        {/* Manga Grid */}
        <div className="mt-6 grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
          {loading && items.length === 0
            ? Array.from({ length: 18 }).map((_, idx) => (
                <div key={idx} className="flex flex-col">
                  <div className="aspect-[2/3] w-full animate-pulse rounded-xl bg-[#12182B]/80 ring-1 ring-white/[0.08]" />
                  <div className="mt-2.5 h-3.5 w-4/5 animate-pulse rounded bg-white/10" />
                  <div className="mt-1.5 h-3 w-1/2 animate-pulse rounded bg-white/[0.06]" />
                </div>
              ))
            : items.map((item, index) => {
                const norm = normalizeMangaLookup(item.title);
                const tracked = findTrackedManga(item, libraryLookup);
                const offlineFolder = offlineByNormTitle.get(norm);
                return (
                  <MangaPosterCard
                    key={`${item.id}-${index}`}
                    item={item}
                    lang={lang}
                    index={index}
                    livingCovers={livingCovers}
                    tracked={tracked}
                    offlineCount={offlineFolder?.chapterCount ?? 0}
                    onSelect={onSelectManga}
                  />
                );
              })}
        </div>

        {/* Unified Numbered Pagination (same design across all tabs, emerald accent) */}
        <PaginationBar
          lang={lang}
          page={page}
          hasNextPage={hasNextPage}
          loading={loading}
          maxPages={300}
          accent="emerald"
          onChangePage={onChangePage}
        />
      </section>
    </div>
  );
}

const MangaPosterCard = memo(function MangaPosterCard({
  item,
  lang,
  index,
  livingCovers,
  tracked,
  offlineCount = 0,
  onSelect,
}: {
  item: MangaMediaItem;
  lang: AppLanguage;
  index: number;
  livingCovers: boolean;
  tracked?: LibraryEntry;
  offlineCount?: number;
  onSelect: (item: MangaMediaItem) => void;
}) {
  const [failed, setFailed] = useState(false);
  const [proxiedUrl, setProxiedUrl] = useState<string | null>(null);
  const pt = lang === "pt-BR";

  useEffect(() => {
    setFailed(false);
    setProxiedUrl(null);
  }, [item.coverUrl, item.id]);

  const kindColor =
    item.country === "KR"
      ? "bg-[#38BDF8] text-[#06121C]"
      : item.country === "CN" || item.country === "TW"
        ? "bg-[#F59E0B] text-[#090B12]"
        : "bg-[#10B981] text-[#06120E]";

  const readCount = tracked?.completedUnits.length ?? 0;
  const totalCh = tracked?.totalUnits ?? item.totalChapters ?? null;
  const remaining =
    totalCh !== null && totalCh > 0 ? Math.max(totalCh - readCount, 0) : null;
  // Prefer official HD cover already stored in library if grid item still has scanlator thumb
  const bestOfficialCover =
    !isOfficialHdCoverUrl(item.coverUrl) && isOfficialHdCoverUrl(tracked?.coverUrl)
      ? tracked!.coverUrl
      : item.coverUrl;
  const effectiveCover = proxiedUrl || bestOfficialCover;
  const effectiveItem =
    bestOfficialCover !== item.coverUrl
      ? { ...item, coverUrl: bestOfficialCover }
      : item;

  return (
    <button
      type="button"
      onClick={() => onSelect(effectiveItem)}
      className="group flex w-full cursor-pointer flex-col text-left active:scale-[0.98]"
    >
      <div className="anime-poster-frame aspect-[2/3] w-full overflow-hidden bg-[#101526] ring-1 ring-white/[0.14] group-hover:ring-[#10B981]/75">
        {effectiveCover && !failed ? (
          <LivingCover
            src={effectiveCover}
            alt={item.title}
            mediaKind="manga"
            enabled={livingCovers}
            genres={item.genres}
            seedKey={item.id}
            loading={index < 18 ? "eager" : "lazy"}
            onError={() => {
              if (!proxiedUrl && item.coverUrl && !item.coverUrl.includes("uploads.mangadex.org")) {
                void api
                  .getMangaPageDataUrl(item.coverUrl, "https://www.mgeko.cc/")
                  .then((u) => setProxiedUrl(u))
                  .catch(() => setFailed(true));
              } else {
                setFailed(true);
              }
            }}
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-[#101526] p-4 text-center text-[#858EA8]">
            <BookOpen className="h-7 w-7 opacity-60" />
            <span className="line-clamp-3 text-xs font-medium text-[#C5CBE0]">
              {item.title}
            </span>
          </div>
        )}

        <div className="anime-poster-sheen" />
        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#060811]/95 via-[#060811]/55 to-transparent" />

        <div className="absolute inset-x-2.5 top-2.5 flex items-start justify-between gap-1.5">
          <div className="flex items-center gap-1">
            {item.score && (
              <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#070A14]/92 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-[#F8F9FC]">
                <Star className="h-2.5 w-2.5 fill-[#FBBF24] text-[#FBBF24]" />
                {item.score}
              </span>
            )}
            {tracked && (
              tracked.isFavorite ? (
                <span
                  title={pt ? "Favorito na sua biblioteca" : "Favorited in your library"}
                  className="inline-flex items-center gap-0.5 rounded-md bg-[#FF2E63] px-1.5 py-0.5 text-[9.5px] font-extrabold text-white shadow"
                >
                  <Heart className="h-2.5 w-2.5 fill-white" />
                  <span>{pt ? "Salvo" : "Saved"}</span>
                </span>
              ) : (
                <span
                  title={pt ? "Salvo na sua biblioteca" : "Saved in your library"}
                  className="inline-flex items-center gap-0.5 rounded-md bg-[#38BDF8] px-1.5 py-0.5 text-[9.5px] font-extrabold text-[#060912] shadow"
                >
                  <BookmarkCheck className="h-2.5 w-2.5" />
                  <span>{pt ? "Salvo" : "Saved"}</span>
                </span>
              )
            )}
            {offlineCount > 0 && (
              <span className="inline-flex items-center gap-0.5 rounded-md bg-[#10B981] px-1.5 py-0.5 font-mono text-[9.5px] font-extrabold text-[#06120E] shadow">
                <HardDrive className="h-2.5 w-2.5" />
                {offlineCount} CBZ
              </span>
            )}
          </div>

          <span
            className={`rounded-md px-1.5 py-0.5 text-[10px] font-bold ${kindColor}`}
          >
            {pt ? item.kindLabelPt : item.kindLabelEn}
          </span>
        </div>

        <div className="absolute inset-x-2.5 bottom-2.5 flex items-center justify-between gap-1.5">
          {tracked ? (
            <span
              className={`truncate rounded-md border px-2 py-0.5 font-mono text-[10.5px] font-bold ${
                remaining !== null && remaining > 0
                  ? "border-[#F59E0B]/45 bg-[#191206]/95 text-[#FDE68A]"
                  : "border-[#10B981]/40 bg-[#061812]/92 text-[#6EE7B7]"
              }`}
            >
              {readCount}
              {totalCh ? `/${totalCh}` : ""}
              {remaining !== null && remaining > 0
                ? pt
                  ? ` · -${remaining}`
                  : ` · ${remaining} left`
                : totalCh && remaining === 0
                  ? pt
                    ? " · Em dia"
                    : " · Caught up"
                  : pt
                    ? " · Salvo"
                    : " · Saved"}
            </span>
          ) : (
            <span className="truncate rounded-md border border-white/12 bg-[#070A14]/92 px-2 py-0.5 font-mono text-[10.5px] font-medium text-[#D5DCF0]">
              {pt ? item.statusPt : item.statusEn}
            </span>
          )}

          <span className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#10B981] px-2 py-0.5 text-[10.5px] font-bold text-[#06120E] opacity-0 transition-opacity duration-150 group-hover:opacity-100">
            <BookOpen className="h-3 w-3" />
            <span>{pt ? "Ler" : "Read"}</span>
          </span>
        </div>
      </div>

      <div className="mt-2.5 px-0.5">
        <h3 className="line-clamp-2 font-display text-[14px] font-semibold leading-snug text-[#F8F9FC] transition-colors group-hover:text-[#6EE7B7]">
          {item.title}
        </h3>
        <div className="mt-0.5 flex items-center gap-1.5 truncate text-[11.5px] text-[#9DA6C2]">
          <span>{item.author || (pt ? item.kindLabelPt : item.kindLabelEn)}</span>
          {item.genres[0] && (
            <>
              <span>/</span>
              <span className="truncate">{item.genres[0]}</span>
            </>
          )}
        </div>
      </div>
    </button>
  );
});
