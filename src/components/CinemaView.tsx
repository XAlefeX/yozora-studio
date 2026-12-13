import { memo, useEffect, useMemo, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  CalendarClock,
  ChevronLeft,
  ChevronRight,
  Clapperboard,
  Download,
  Film,
  Flame,
  Play,
  RefreshCw,
  Star,
  Tv,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import type { CinemaFeedKind, CinemaMediaItem } from "../types/anime";
import { LivingCover } from "./LivingCover";
import { PaginationBar } from "./PaginationBar";

const CINEMA_GENRES = [
  { value: "Todos", pt: "Todos os gêneros", en: "All genres" },
  { value: "Action", pt: "Ação", en: "Action" },
  { value: "Sci-Fi", pt: "Ficção Científica", en: "Sci-Fi" },
  { value: "Thriller", pt: "Suspense", en: "Thriller" },
  { value: "Horror", pt: "Terror", en: "Horror" },
  { value: "Drama", pt: "Drama", en: "Drama" },
  { value: "Comedy", pt: "Comédia", en: "Comedy" },
  { value: "Adventure", pt: "Aventura", en: "Adventure" },
  { value: "Crime", pt: "Policial", en: "Crime" },
  { value: "Fantasy", pt: "Fantasia", en: "Fantasy" },
  { value: "Animation", pt: "Animação", en: "Animation" },
  { value: "Romance", pt: "Romance", en: "Romance" },
  { value: "War", pt: "Guerra", en: "War" },
  { value: "Documentary", pt: "Documentário", en: "Documentary" },
];

interface CinemaViewProps {
  lang: AppLanguage;
  feed: CinemaFeedKind;
  onChangeFeed: (feed: CinemaFeedKind) => void;
  genre: string;
  onChangeGenre: (genre: string) => void;
  searchActive: boolean;
  onClearSearch: () => void;
  catalogTitle: string;
  catalogSubtitle: string;
  heroItems: CinemaMediaItem[];
  items: CinemaMediaItem[];
  page: number;
  hasNextPage: boolean;
  onChangePage: (page: number) => void;
  loading: boolean;
  error: string | null;
  onRefresh: () => void;
  onSelectItem: (item: CinemaMediaItem) => void;
  onHoverItem?: (item: CinemaMediaItem) => void;
  onOpenExternal: (url: string) => void;
  livingCovers?: boolean;
  /** Entre o destaque e os feeds (ex.: "Continuar assistindo" de filmes e séries). */
  continueSlot?: ReactNode;
}

export function CinemaView({
  lang,
  feed,
  onChangeFeed,
  genre,
  onChangeGenre,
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
  onRefresh,
  onSelectItem,
  onHoverItem,
  onOpenExternal,
  livingCovers = false,
  continueSlot,
}: CinemaViewProps) {
  const t = uiCopy(lang);
  const [heroIdx, setHeroIdx] = useState(0);
  const [heroPaused, setHeroPaused] = useState(false);
  const [sourceSiteFilter, setSourceSiteFilter] = useState<string>("all");

  useEffect(() => {
    setSourceSiteFilter("all");
  }, [feed]);

  useEffect(() => {
    setHeroIdx(0);
  }, [heroItems.length]);

  useEffect(() => {
    if (heroItems.length <= 1 || heroPaused) return;
    const id = window.setInterval(() => {
      setHeroIdx((prev) => (prev + 1) % heroItems.length);
    }, 7500);
    return () => window.clearInterval(id);
  }, [heroItems.length, heroPaused]);

  const feedOptions: Array<{ id: CinemaFeedKind; label: string; isRecent?: boolean }> = [
    { id: "releases", label: t.cinemaFeedReleases },
    { id: "recent_aired", label: t.cinemaFeedRecentAired },
    { id: "movies_popular", label: t.cinemaFeedMoviesPopular },
    { id: "series_popular", label: t.cinemaFeedSeriesPopular },
    { id: "movies_top", label: t.cinemaFeedMoviesTop },
    { id: "series_top", label: t.cinemaFeedSeriesTop },
    { id: "recent_uploads", label: t.cinemaFeedRecentUploads, isRecent: true },
  ];

  const isRecentUploads = !searchActive && feed === "recent_uploads";

  const availableSites = useMemo(() => {
    if (!isRecentUploads) return [];
    const counts = new Map<string, number>();
    for (const item of items) {
      if (item.sourceSite) {
        counts.set(item.sourceSite, (counts.get(item.sourceSite) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries()).map(([site, count]) => ({
      site,
      count,
    }));
  }, [isRecentUploads, items]);

  const visibleItems = useMemo(() => {
    if (!isRecentUploads) return items;
    if (sourceSiteFilter !== "all") {
      return items.filter((item) => item.sourceSite === sourceSiteFilter);
    }
    // Deduplicate across sites when viewing "Todos os Sites", preserving ApacheTorrents order first
    const seen = new Set<string>();
    const deduped: CinemaMediaItem[] = [];
    for (const item of items) {
      const key =
        item.titlePt
          .toLowerCase()
          .normalize("NFD")
          .replace(/[\u0300-\u036f]/g, "")
          .replace(/[^a-z0-9]+/g, "") +
        ":" +
        (item.uploadSeason ?? 0);
      if (!seen.has(key)) {
        seen.add(key);
        deduped.push(item);
      }
    }
    return deduped;
  }, [isRecentUploads, items, sourceSiteFilter]);

  const activeHero =
    heroItems.length > 0 ? heroItems[heroIdx % heroItems.length] : null;

  return (
    <div className="space-y-7">
      {/* 4K Cinema Hero Spotlight */}
      {!searchActive && activeHero && (
        <section
          aria-label={t.featuredBadge}
          data-dark-surface="true"
          onMouseEnter={() => setHeroPaused(true)}
          onMouseLeave={() => setHeroPaused(false)}
          className="yozora-stage relative overflow-hidden rounded-2xl border border-[#F59E0B]/20"
        >
          <AnimatePresence mode="sync">
            <motion.div
              key={activeHero.imdbId + "-cinema-bg"}
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.45, ease: "easeOut" }}
              className="pointer-events-none absolute inset-0"
            >
              <img
                src={activeHero.backdropUrl || activeHero.posterUrl}
                alt=""
                aria-hidden="true"
                className="h-full w-full object-cover object-center opacity-78 saturate-[1.15]"
              />
              <div
                className="absolute inset-0"
                style={{
                  background:
                    "linear-gradient(90deg, rgba(8, 9, 14, 0.94) 0%, rgba(8, 9, 14, 0.76) 50%, rgba(8, 9, 14, 0.25) 100%)",
                }}
              />
              <div className="absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#08090E]/92 to-transparent" />
            </motion.div>
          </AnimatePresence>

          <div className="relative z-10 flex flex-col justify-between gap-5 p-5 sm:p-7 lg:flex-row lg:items-center">
            <AnimatePresence mode="wait">
              <motion.div
                key={activeHero.imdbId + "-cinema-copy-" + lang}
                initial={{ opacity: 0, y: 10 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -8 }}
                transition={{ type: "spring", bounce: 0, duration: 0.36 }}
                className="max-w-2xl flex-1 space-y-2.5"
              >
                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <span className="inline-flex items-center gap-1.5 rounded-md bg-[#F59E0B] px-2.5 py-1 font-display font-bold text-[#090B12]">
                    <Clapperboard className="h-3.5 w-3.5" />
                    <span>
                      {activeHero.mediaType === "series"
                        ? t.cinemaSeriesTag
                        : t.cinemaMovieTag}
                    </span>
                  </span>

                  {activeHero.imdbRating && (
                    <span className="inline-flex items-center gap-1 rounded-md border border-[#F59E0B]/40 bg-[#0A0C14]/92 px-2.5 py-1 font-mono font-bold text-[#FDE68A]">
                      <Star className="h-3.5 w-3.5 fill-[#F59E0B] text-[#F59E0B]" />
                      IMDb {activeHero.imdbRating}
                      {activeHero.voteCount
                        ? ` · ${t.cinemaVotesLabel(activeHero.voteCount)}`
                        : ""}
                    </span>
                  )}

                  {activeHero.metascore && (
                    <span className="rounded-md bg-[#10B981]/20 px-2 py-1 font-mono font-bold text-[#6EE7B7]">
                      Metascore {activeHero.metascore}
                    </span>
                  )}

                  {activeHero.isUnreleased && (
                    <span className="inline-flex items-center gap-1 rounded-md bg-[#F59E0B]/25 px-2.5 py-1 font-display font-bold text-[#FDE68A] ring-1 ring-[#F59E0B]/50">
                      <CalendarClock className="h-3.5 w-3.5" />
                      {t.notReleasedBadge}
                    </span>
                  )}

                  {activeHero.year && (
                    <span className="rounded-md border border-white/15 bg-[#0A0C14]/75 px-2.5 py-1 font-mono text-[#E2E6F3]">
                      {activeHero.year}
                    </span>
                  )}

                  {activeHero.runtime && (
                    <span className="rounded-md border border-white/12 bg-[#0A0C14]/70 px-2.5 py-1 text-[#C5CBE0]">
                      {activeHero.runtime}
                    </span>
                  )}
                </div>

                <div>
                  <h1 className="line-clamp-2 font-display text-2xl font-extrabold tracking-tight text-white sm:text-4xl">
                    {lang === "en"
                      ? activeHero.titleOriginal
                      : activeHero.titlePt}
                  </h1>
                  {activeHero.titleOriginal.toLowerCase() !==
                    activeHero.titlePt.toLowerCase() && (
                    <p className="mt-0.5 line-clamp-1 text-xs font-medium text-[#C5CBE0] sm:text-sm">
                      {lang === "en"
                        ? activeHero.titlePt
                        : activeHero.titleOriginal}
                    </p>
                  )}
                </div>

                {activeHero.genres.length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {activeHero.genres.slice(0, 5).map((g) => (
                      <span
                        key={g}
                        className="rounded-md border border-white/12 bg-white/[0.07] px-2 py-0.5 text-[11.5px] font-medium text-[#E8ECF8]"
                      >
                        {g}
                      </span>
                    ))}
                  </div>
                )}

                {activeHero.synopsis && (
                  <p className="line-clamp-3 max-w-xl text-sm leading-relaxed text-[#D5DCF0]">
                    {activeHero.synopsis}
                  </p>
                )}

                <div className="flex flex-wrap items-center gap-3 pt-1.5">
                  <button
                    type="button"
                    onClick={() => onSelectItem(activeHero)}
                    className="cinema-btn-gold h-11 px-5 text-sm"
                  >
                    <Download className="h-4 w-4" strokeWidth={2.2} />
                    <span>{t.cinemaDetailsCta}</span>
                  </button>

                  {activeHero.trailerUrl && (
                    <button
                      type="button"
                      onClick={() => onOpenExternal(activeHero.trailerUrl!)}
                      className="anime-btn-ghost h-11 px-4 text-sm"
                    >
                      <Play className="h-4 w-4 fill-current" />
                      <span>{t.watchTrailer}</span>
                    </button>
                  )}
                </div>
              </motion.div>
            </AnimatePresence>

            <AnimatePresence mode="wait">
              <motion.button
                key={activeHero.imdbId + "-cinema-poster"}
                type="button"
                onClick={() => onSelectItem(activeHero)}
                initial={{ opacity: 0, scale: 0.95 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.96 }}
                transition={{ type: "spring", bounce: 0, duration: 0.36 }}
                className="group hidden shrink-0 cursor-pointer lg:block"
              >
                <div className="cinema-poster-frame h-64 w-44 overflow-hidden bg-[#10131F] ring-1 ring-[#F59E0B]/35 shadow-2xl">
                  <img
                    src={activeHero.posterUrl}
                    alt={activeHero.titlePt}
                    className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                  />
                </div>
              </motion.button>
            </AnimatePresence>
          </div>

          {heroItems.length > 1 && (
            <div className="relative z-10 flex items-center justify-between border-t border-white/[0.1] bg-[#08090E]/70 px-6 py-2.5 sm:px-8">
              <div className="flex items-center gap-1.5">
                {heroItems.map((slide, i) => {
                  const selected = i === heroIdx % heroItems.length;
                  return (
                    <button
                      key={slide.imdbId}
                      type="button"
                      aria-label={slide.titlePt}
                      onClick={() => setHeroIdx(i)}
                      className={`h-2 cursor-pointer rounded-full transition-[width,background-color] duration-200 ${
                        selected
                          ? "w-8 bg-[#F59E0B]"
                          : "w-2.5 bg-white/25 hover:bg-white/50"
                      }`}
                    />
                  );
                })}
              </div>

              <div className="flex items-center gap-1.5">
                <span className="mr-2 font-mono text-xs text-[#9DA6C2]">
                  {(heroIdx % heroItems.length) + 1} / {heroItems.length}
                </span>
                <button
                  type="button"
                  onClick={() =>
                    setHeroIdx(
                      (prev) => (prev - 1 + heroItems.length) % heroItems.length,
                    )
                  }
                  className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#E2E6F3] hover:bg-white/[0.14]"
                >
                  <ChevronLeft className="h-4 w-4" />
                </button>
                <button
                  type="button"
                  onClick={() =>
                    setHeroIdx((prev) => (prev + 1) % heroItems.length)
                  }
                  className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#E2E6F3] hover:bg-white/[0.14]"
                >
                  <ChevronRight className="h-4 w-4" />
                </button>
              </div>
            </div>
          )}
        </section>
      )}

      {!searchActive && continueSlot}

      {/* Cinema Feed & Genre Bar */}
      <section className="yozora-stage space-y-4 rounded-2xl border border-[#F59E0B]/15 p-4 sm:p-5">
        <div className="flex flex-col justify-between gap-3 lg:flex-row lg:items-center">
          <div className="flex flex-wrap items-center gap-1.5">
            {feedOptions.map((opt) => {
              const active = !searchActive && feed === opt.id;
              return (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => {
                    if (searchActive) onClearSearch();
                    onChangeFeed(opt.id);
                  }}
                  className={`relative cursor-pointer rounded-lg px-3.5 py-2 text-xs font-semibold transition-colors ${
                    active
                      ? "text-[#090B12]"
                      : "text-[#C5CBE0] hover:text-white"
                  }`}
                >
                  {active && (
                    <motion.span
                      layoutId="cinema-feed-pill"
                      transition={{ type: "spring", bounce: 0, duration: 0.3 }}
                      className="absolute inset-0 rounded-lg bg-[#F59E0B]"
                    />
                  )}
                  <span className="relative z-10 inline-flex items-center gap-1.5 font-display">
                    {opt.isRecent && (
                      <Flame
                        className={`h-3.5 w-3.5 ${
                          active ? "text-[#090B12]" : "text-[#F59E0B]"
                        }`}
                      />
                    )}
                    {opt.label}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {!isRecentUploads && (
              <select
                value={genre}
                onChange={(e) => onChangeGenre(e.target.value)}
                className="h-9 rounded-lg border border-white/15 bg-[#090C16]/90 px-3 text-xs font-medium text-white"
              >
                {CINEMA_GENRES.map((g) => (
                  <option key={g.value} value={g.value}>
                    {lang === "en" ? g.en : g.pt}
                  </option>
                ))}
              </select>
            )}

            <button
              type="button"
              onClick={onRefresh}
              className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-[#090C16]/90 text-[#C5CBE0] hover:text-white"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loading ? "animate-spin text-[#F59E0B]" : ""}`}
              />
            </button>
          </div>
        </div>

        {isRecentUploads && availableSites.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 border-t border-white/[0.08] pt-3">
            <button
              type="button"
              onClick={() => setSourceSiteFilter("all")}
              className={`cursor-pointer rounded-md border px-2.5 py-1 text-[11.5px] font-semibold transition-colors ${
                sourceSiteFilter === "all"
                  ? "border-[#10B981]/60 bg-[#10B981]/20 text-[#6EE7B7]"
                  : "border-white/12 bg-white/[0.04] text-[#C5CBE0] hover:border-white/25 hover:text-white"
              }`}
            >
              {t.cinemaAllSites}
            </button>
            {availableSites.map(({ site, count }) => (
              <button
                key={site}
                type="button"
                onClick={() => setSourceSiteFilter(site)}
                className={`cursor-pointer rounded-md border px-2.5 py-1 text-[11.5px] font-semibold transition-colors ${
                  sourceSiteFilter === site
                    ? "border-[#F59E0B]/70 bg-[#F59E0B]/20 text-[#FDE68A]"
                    : "border-white/12 bg-white/[0.04] text-[#C5CBE0] hover:border-white/25 hover:text-white"
                }`}
              >
                <span>{site}</span>
                <span className="ml-1.5 font-mono text-[10.5px] opacity-75">
                  {count}
                </span>
              </button>
            ))}
          </div>
        )}

        <div className="flex items-baseline justify-between border-t border-white/[0.08] pt-3">
          <div>
            <h2 className="font-display text-lg font-bold text-white sm:text-xl">
              {catalogTitle}
            </h2>
            <p className="text-xs text-[#9DA6C2]">{catalogSubtitle}</p>
          </div>
          <div className="flex items-center gap-3 font-mono text-xs text-[#9DA6C2]">
            {isRecentUploads && (
              <span className="rounded-md border border-[#F59E0B]/35 bg-[#F59E0B]/15 px-2 py-0.5 font-semibold text-[#FDE68A]">
                {t.pageLabel(page)}
              </span>
            )}
            <span>{t.titlesCount(visibleItems.length)}</span>
          </div>
        </div>
      </section>

      {/* Cinema Poster Grid */}
      {error ? (
        <div className="yozora-stage rounded-2xl p-8 text-center text-sm text-[#FDE68A]">
          {error}
        </div>
      ) : loading ? (
        <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
          {Array.from({ length: 18 }).map((_, idx) => (
            <div key={idx} className="flex flex-col">
              <div className="cinema-poster-frame aspect-[2/3] w-full animate-pulse bg-[#141724]/80 ring-1 ring-white/[0.08]" />
              <div className="mt-2.5 h-3.5 w-4/5 animate-pulse rounded bg-white/10" />
              <div className="mt-1.5 h-3 w-1/2 animate-pulse rounded bg-white/[0.06]" />
            </div>
          ))}
        </div>
      ) : visibleItems.length === 0 ? (
        <div className="yozora-stage rounded-2xl p-12 text-center text-sm text-[#C5CBE0]">
          {t.emptyCatalog}
        </div>
      ) : (
        <>
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
            {visibleItems.map((item, idx) => (
              <CinemaPosterCard
                key={`${item.imdbId}-${item.sourceSite || ""}-${page}-${idx}`}
                item={item}
                lang={lang}
                index={idx}
                livingCovers={livingCovers}
                onSelect={onSelectItem}
                onHover={onHoverItem}
              />
            ))}
          </div>

          {/* Unified Multi-Page Numbered Pagination across ALL Cinema Feeds (Gold accent) */}
          <PaginationBar
            lang={lang}
            page={page}
            hasNextPage={hasNextPage}
            loading={loading}
            maxPages={isRecentUploads ? 50 : 40}
            accent="gold"
            hintText={isRecentUploads ? t.olderUploadsHint : undefined}
            onChangePage={onChangePage}
          />
        </>
      )}
    </div>
  );
}

const CinemaPosterCard = memo(function CinemaPosterCard({
  item,
  lang,
  index,
  livingCovers,
  onSelect,
  onHover,
}: {
  item: CinemaMediaItem;
  lang: AppLanguage;
  index: number;
  livingCovers: boolean;
  onSelect: (item: CinemaMediaItem) => void;
  onHover?: (item: CinemaMediaItem) => void;
}) {
  const [imgFailed, setImgFailed] = useState(false);
  const t = uiCopy(lang);
  const primaryTitle = lang === "en" ? item.titleOriginal : item.titlePt;
  const relDateLabel = lang === "en" ? item.releaseDateEn : item.releaseDatePt;
  const isUpcomingRelease =
    Boolean(item.isUnreleased) ||
    (Boolean(relDateLabel) &&
      (relDateLabel?.startsWith("Estreia:") ||
        relDateLabel?.startsWith("Release:") ||
        relDateLabel?.startsWith("Próximo") ||
        relDateLabel?.startsWith("Next")));

  return (
    <button
      type="button"
      onClick={() => onSelect(item)}
      onMouseEnter={() => onHover?.(item)}
      className="group flex w-full cursor-pointer flex-col text-left transition-transform duration-150 active:scale-[0.98]"
    >
      <div className="cinema-poster-frame aspect-[2/3] w-full overflow-hidden bg-[#10131F] ring-1 ring-white/[0.14] group-hover:ring-[#F59E0B]/75">
        {item.posterUrl && !imgFailed ? (
          <LivingCover
            src={item.posterUrl}
            alt={primaryTitle}
            enabled={livingCovers}
            genres={item.genres}
            seedKey={`cinema-${item.imdbId}`}
            loading={index < 18 ? "eager" : "lazy"}
            onError={() => setImgFailed(true)}
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-[#10131F] p-4 text-center text-[#858EA8]">
            <Film className="h-7 w-7 opacity-60" strokeWidth={1.5} />
            <span className="line-clamp-3 text-xs font-medium text-[#C5CBE0]">
              {primaryTitle}
            </span>
          </div>
        )}

        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#08090E]/95 via-[#08090E]/55 to-transparent" />

        <div className="absolute inset-x-2.5 top-2.5 flex items-start justify-between gap-1.5">
          {item.isUnreleased ? (
            <span className="inline-flex items-center gap-1 rounded-md bg-[#F59E0B] px-1.5 py-0.5 text-[10px] font-extrabold text-[#090B12] shadow">
              <CalendarClock className="h-2.5 w-2.5" />
              {t.notReleasedShort}
            </span>
          ) : item.imdbRating ? (
            <span className="inline-flex items-center gap-1 rounded-md border border-[#F59E0B]/40 bg-[#08090E]/92 px-1.5 py-0.5 font-mono text-[11px] font-bold text-[#FDE68A]">
              <Star className="h-2.5 w-2.5 fill-[#F59E0B] text-[#F59E0B]" />
              {item.imdbRating}
            </span>
          ) : item.sourceSite ? (
            <span className="max-w-[115px] truncate rounded-md border border-[#10B981]/45 bg-[#08090E]/92 px-1.5 py-0.5 text-[10px] font-bold text-[#6EE7B7]">
              {item.sourceSite}
            </span>
          ) : (
            <span />
          )}

          <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#08090E]/92 px-1.5 py-0.5 text-[10.5px] font-semibold text-[#E2E6F3]">
            {item.mediaType === "series" ? (
              <Tv className="h-2.5 w-2.5 text-[#FBBF24]" />
            ) : (
              <Film className="h-2.5 w-2.5 text-[#FBBF24]" />
            )}
            {item.mediaType === "series" ? t.cinemaSeriesTag : t.cinemaMovieTag}
          </span>
        </div>

        <div className="absolute inset-x-2.5 bottom-2.5 flex items-center justify-between gap-1.5">
          <span className="truncate rounded-md border border-white/12 bg-[#08090E]/92 px-2 py-0.5 font-mono text-[10.5px] font-medium text-[#F8F9FC]">
            {item.isUnreleased
              ? t.notReleasedBadge
              : item.uploadBadge || item.year || "IMDb"}
          </span>

          <span className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#F59E0B] px-2 py-0.5 text-[10.5px] font-bold text-[#090B12] opacity-0 transition-opacity duration-150 group-hover:opacity-100">
            {item.isUnreleased ? (
              <>
                <CalendarClock className="h-3 w-3" strokeWidth={2.4} />
                <span>{t.notReleasedShort}</span>
              </>
            ) : (
              <>
                <Download className="h-3 w-3" strokeWidth={2.4} />
                <span>{t.downloadCardAction}</span>
              </>
            )}
          </span>
        </div>
      </div>

      <div className="mt-2.5 px-0.5">
        <h3 className="line-clamp-2 font-display text-[14px] font-semibold leading-snug text-[#F8F9FC] transition-colors group-hover:text-[#FBBF24]">
          {primaryTitle}
        </h3>
        <div className="mt-0.5 flex items-center gap-1.5 truncate text-[11.5px] text-[#9DA6C2]">
          {isUpcomingRelease && relDateLabel ? (
            <span className="truncate font-medium text-[#FDE68A]">
              {relDateLabel}
            </span>
          ) : item.sourceSite ? (
            <>
              <span className="truncate text-[#6EE7B7]">{item.sourceSite}</span>
              {item.year && <span>·</span>}
              {item.year && <span className="font-mono">{item.year}</span>}
            </>
          ) : (
            <>
              {item.genres[0] && (
                <span className="truncate">{item.genres[0]}</span>
              )}
              {item.genres[0] && item.runtime && <span>·</span>}
              {item.runtime && (
                <span className="font-mono">{item.runtime}</span>
              )}
            </>
          )}
        </div>
      </div>
    </button>
  );
});
