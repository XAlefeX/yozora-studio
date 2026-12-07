import { useCallback, useEffect, useMemo, useState } from "react";
import {
  BookOpen,
  CalendarClock,
  Clock,
  Film,
  Heart,
  Loader2,
  RefreshCw,
  Search,
  Star,
  Tv,
  X,
} from "lucide-react";
import { localizeWeekday, uiCopy, type AppLanguage } from "../lib/i18n";
import { api, toCachedCoverUrl } from "../lib/tauri";
import type {
  AiringDayGroup,
  CatalogMediaItem,
  CinemaMediaItem,
  CinemaScheduleItem,
  CinemaScheduleResponse,
  MangaMediaItem,
  MangaScheduleUpdateItem,
  SeasonalAnime,
} from "../types/anime";
import { PaginationBar } from "./PaginationBar";

type ScheduleTab = "anime" | "series" | "movies" | "manga";

interface ScheduleViewProps {
  lang: AppLanguage;
  onSelectAnime: (item: CatalogMediaItem) => void;
  onSelectCinema: (item: CinemaMediaItem) => void;
  onSelectManga?: (item: MangaMediaItem) => void;
}

const WEEKDAY_ORDER = [
  "Segunda-feira",
  "Terça-feira",
  "Quarta-feira",
  "Quinta-feira",
  "Sexta-feira",
  "Sábado",
  "Domingo",
];

function seasonalToCatalogItem(s: SeasonalAnime): CatalogMediaItem {
  return {
    anilistId: s.anilistId,
    malId: s.malId,
    malUrl: s.malUrl,
    titleRomaji: s.titleRomaji,
    titleEnglish: s.titleEnglish,
    titleNative: s.titleNative,
    displayTitle: s.titleRomaji,
    coverUrl: s.coverUrl,
    bannerUrl: s.bannerUrl,
    synopsis: s.synopsis,
    score: s.score,
    popularity: null,
    statusPt: s.statusPt,
    rawStatus: s.rawStatus,
    formatPt: s.format || "Série TV",
    seasonLabelPt: null,
    season: s.season,
    seasonYear: s.seasonYear,
    totalEpisodes: s.totalEpisodes,
    nextEpisode: s.nextEpisode,
    nextAiringAt: s.nextAiringAt,
    weekdayPt: s.weekdayPt,
    airingTimeBrt: s.airingTimeBrt,
    studio: s.studio,
    genresPt: s.genres,
    trailerUrl: null,
  };
}

export function ScheduleView({
  lang,
  onSelectAnime,
  onSelectCinema,
  onSelectManga,
}: ScheduleViewProps) {
  const t = uiCopy(lang);
  const [tab, setTab] = useState<ScheduleTab>("anime");
  const [groups, setGroups] = useState<AiringDayGroup[]>([]);
  const [cinemaSchedule, setCinemaSchedule] =
    useState<CinemaScheduleResponse | null>(null);
  const [mangaUpdates, setMangaUpdates] = useState<MangaScheduleUpdateItem[]>([]);
  const [mangaPage, setMangaPage] = useState(1);
  const [mangaTotalMatched, setMangaTotalMatched] = useState(0);
  const [mangaTotalSaved, setMangaTotalSaved] = useState(0);
  const [mangaHasNextPage, setMangaHasNextPage] = useState(false);
  const [mangaSearch, setMangaSearch] = useState("");
  const [mangaStatusFilter, setMangaStatusFilter] = useState("all");
  const [brokenCovers, setBrokenCovers] = useState<Set<string>>(() => new Set());
  const [loadingAnime, setLoadingAnime] = useState(true);
  const [loadingCinema, setLoadingCinema] = useState(true);
  const [loadingManga, setLoadingManga] = useState(false);
  const [selectedDay, setSelectedDay] = useState<string>("Todos");
  const [scheduleFilter, setScheduleFilter] = useState("");

  const todayPt = useMemo(() => {
    const jsDay = new Date().getDay();
    const map = [
      "Domingo",
      "Segunda-feira",
      "Terça-feira",
      "Quarta-feira",
      "Quinta-feira",
      "Sexta-feira",
      "Sábado",
    ];
    return map[jsDay];
  }, []);

  const loadAll = useCallback(async () => {
    setLoadingAnime(true);
    setLoadingCinema(true);
    await Promise.all([
      api
        .getLiveAiringCalendar()
        .then((data) => {
          const sorted = [...data].sort(
            (a, b) =>
              WEEKDAY_ORDER.indexOf(a.weekday) -
              WEEKDAY_ORDER.indexOf(b.weekday),
          );
          setGroups(sorted);
        })
        .catch(() => {})
        .finally(() => setLoadingAnime(false)),
      api
        .getCinemaSchedule(lang)
        .then(setCinemaSchedule)
        .catch(() => {})
        .finally(() => setLoadingCinema(false)),
    ]);
  }, [lang]);

  const loadMangaUpdates = useCallback(
    async (
      targetPage = mangaPage,
      checkLive = false,
      searchOverride = mangaSearch,
      statusOverride = mangaStatusFilter,
    ) => {
      setLoadingManga(true);
      try {
        const res = await api.getMangaSchedulePage({
          page: targetPage,
          perPage: 24,
          search: searchOverride.trim() || undefined,
          statusFilter: statusOverride !== "all" ? statusOverride : undefined,
          checkLive,
        });
        setMangaUpdates(res.items);
        setMangaTotalMatched(res.totalMatched);
        setMangaTotalSaved(res.totalSavedMangas);
        setMangaHasNextPage(res.hasNextPage);
      } catch {
        // non-blocking
      } finally {
        setLoadingManga(false);
      }
    },
    [mangaPage, mangaSearch, mangaStatusFilter],
  );

  useEffect(() => {
    void loadAll();
    // Pre-fetch count badge for Tracked Manga tab immediately
    void api
      .getMangaSchedulePage({ page: 1, perPage: 24, checkLive: false })
      .then((res) => {
        setMangaTotalSaved(res.totalSavedMangas);
      })
      .catch(() => {});
  }, [loadAll]);

  useEffect(() => {
    if (tab !== "manga") return;
    const id = window.setTimeout(() => {
      void loadMangaUpdates(mangaPage, false, mangaSearch, mangaStatusFilter);
    }, mangaSearch.trim() ? 280 : 0);
    return () => window.clearTimeout(id);
  }, [tab, mangaPage, mangaSearch, mangaStatusFilter, loadMangaUpdates]);

  const visibleGroups = useMemo(() => {
    if (selectedDay === "Todos") return groups;
    return groups.filter((g) => g.weekday === selectedDay);
  }, [groups, selectedDay]);

  const isLoadingActive =
    tab === "anime"
      ? loadingAnime
      : tab === "manga"
        ? loadingManga
        : loadingCinema;

  const renderCinemaScheduleGrid = (
    items: CinemaScheduleItem[],
    emptyText: string,
  ) => {
    if (loadingCinema) {
      return (
        <div className="yozora-stage flex items-center justify-center gap-3 rounded-2xl p-12 text-sm text-[#D5DCF0]">
          <Loader2 className="h-5 w-5 animate-spin text-[#F59E0B]" />
          <span>
            {lang === "pt-BR"
              ? "Consultando todas as datas de lançamento no IMDb e TVMaze..."
              : "Syncing all upcoming IMDb & TVMaze release dates..."}
          </span>
        </div>
      );
    }

    const q = scheduleFilter.trim().toLowerCase();
    const filtered = q
      ? items.filter((entry) => {
          const hay = [
            entry.media.titlePt,
            entry.media.titleOriginal,
            entry.episodeBadgePt ?? "",
            entry.episodeBadgeEn ?? "",
            entry.episodeTitle ?? "",
            entry.dateLabelPt,
            entry.dateLabelEn,
            ...entry.media.genres,
          ]
            .join(" ")
            .toLowerCase();
          return hay.includes(q);
        })
      : items;

    if (items.length === 0) {
      return (
        <div className="yozora-stage rounded-2xl p-12 text-center text-sm text-[#C5CBE0]">
          {emptyText}
        </div>
      );
    }

    return (
      <div className="space-y-4">
        {/* Quick Filter Bar for Full Synchronized Series / Movies Schedule */}
        <div className="yozora-stage flex flex-col gap-3 rounded-xl px-4 py-3 sm:flex-row sm:items-center sm:justify-between">
          <div className="relative flex-1 max-w-md">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[#9DA6C2]" />
            <input
              type="text"
              value={scheduleFilter}
              onChange={(e) => setScheduleFilter(e.target.value)}
              placeholder={t.scheduleFilterPlaceholder}
              className="h-9 w-full rounded-lg border border-white/15 bg-[#090C16]/90 pr-8 pl-9 text-xs text-white placeholder-[#858EA8] focus:border-[#F59E0B]"
            />
            {scheduleFilter && (
              <button
                type="button"
                aria-label={t.clearSearch}
                onClick={() => setScheduleFilter("")}
                className="absolute top-1/2 right-2 -translate-y-1/2 cursor-pointer text-[#9DA6C2] hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
          <span className="font-mono text-xs text-[#9DA6C2]">
            {filtered.length === items.length
              ? t.titlesCount(items.length)
              : `${filtered.length} / ${items.length}`}
          </span>
        </div>

        {filtered.length === 0 ? (
          <div className="yozora-stage rounded-2xl p-10 text-center text-sm text-[#C5CBE0]">
            {emptyText}
          </div>
        ) : (
          <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
            {filtered.map((entry) => {
              const cardTitle =
                lang === "en"
                  ? entry.media.titleOriginal
                  : entry.media.titlePt;
              const dateLabel =
                lang === "en" ? entry.dateLabelEn : entry.dateLabelPt;
              const countdown =
                lang === "en" ? entry.countdownEn : entry.countdownPt;
              const epBadge =
                lang === "en" ? entry.episodeBadgeEn : entry.episodeBadgePt;
              const isSoon =
                countdown === "Hoje" ||
                countdown === "Today" ||
                countdown === "Amanhã" ||
                countdown === "Tomorrow";

              return (
                <button
                  key={`${entry.media.imdbId}-${entry.dateIso}-${epBadge || "m"}`}
                  type="button"
                  onClick={() => onSelectCinema(entry.media)}
                  className="yozora-panel group flex cursor-pointer items-center gap-3.5 rounded-xl p-3 text-left transition-colors hover:border-[#F59E0B]/65"
                >
                  <img
                    src={toCachedCoverUrl(entry.media.posterUrl, {
                      title: cardTitle,
                      kind: entry.media.mediaType,
                    })}
                    alt={cardTitle}
                    loading="lazy"
                    decoding="async"
                    className="h-22 w-16 shrink-0 rounded-lg bg-[#101526] object-cover"
                  />
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span
                        className={`inline-flex items-center gap-1 rounded px-2 py-0.5 font-mono font-bold ${
                          isSoon
                            ? "bg-[#F59E0B] text-[#090B12]"
                            : "bg-[#F59E0B]/20 text-[#FDE68A]"
                        }`}
                      >
                        <CalendarClock className="h-3 w-3" />
                        {countdown}
                      </span>
                      <span className="font-mono text-[#D5DCF0]">
                        {dateLabel}
                      </span>
                      {entry.media.imdbRating && (
                        <span className="ml-auto inline-flex items-center gap-0.5 font-mono text-[#FDE68A]">
                          <Star className="h-3 w-3 fill-[#F59E0B] text-[#F59E0B]" />
                          {entry.media.imdbRating}
                        </span>
                      )}
                    </div>

                    <h3 className="line-clamp-1 font-display text-sm font-bold text-white group-hover:text-[#FBBF24]">
                      {cardTitle}
                    </h3>

                    <div className="flex flex-wrap items-center gap-1.5 text-xs text-[#9DA6C2]">
                      {entry.media.isUnreleased && (
                        <span className="rounded bg-[#F59E0B]/25 px-1.5 py-0.5 text-[10.5px] font-bold text-[#FDE68A]">
                          {t.notReleasedShort}
                        </span>
                      )}
                      {epBadge ? (
                        <span className="rounded bg-[#6366F1]/25 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-[#C7D2FE]">
                          {epBadge}
                        </span>
                      ) : (
                        <span className="rounded bg-white/10 px-1.5 py-0.5 text-[11px] text-[#E2E6F3]">
                          {t.cinemaMovieTag}
                        </span>
                      )}
                      {entry.episodeTitle ? (
                        <span className="truncate">{entry.episodeTitle}</span>
                      ) : entry.media.genres[0] ? (
                        <span className="truncate">
                          {entry.media.genres.slice(0, 2).join(" · ")}
                        </span>
                      ) : null}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        )}
      </div>
    );
  };

  return (
    <div className="space-y-6">
      <div className="yozora-stage flex flex-col justify-between gap-4 rounded-2xl p-6 sm:flex-row sm:items-center">
        <div>
          <div className="font-jp text-xs font-bold text-[#FF6B8B]">
            週間放送スケジュール · カレンダー
          </div>
          <h1 className="font-display text-2xl font-extrabold text-white sm:text-3xl">
            {t.scheduleTitle}
          </h1>
          <p className="mt-1 text-sm text-[#C5CBE0]">{t.scheduleSub}</p>
        </div>

        <button
          type="button"
          onClick={() => {
            if (tab === "manga") {
              void loadMangaUpdates(mangaPage, true, mangaSearch, mangaStatusFilter);
            } else {
              void loadAll();
            }
          }}
          disabled={isLoadingActive}
          className="anime-btn-ghost h-10 shrink-0 px-4 text-xs"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${isLoadingActive ? "animate-spin" : ""}`}
          />
          <span>{t.refreshSchedule}</span>
        </button>
      </div>

      {/* Category Switcher: Weekly Anime | Upcoming Series Episodes | Upcoming Movies */}
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={() => setTab("anime")}
          className={`inline-flex cursor-pointer items-center gap-2 rounded-xl px-4 py-2.5 font-display text-xs font-bold transition-colors ${
            tab === "anime"
              ? "bg-[#FF2E63] text-white"
              : "yozora-panel text-[#D5DCF0] hover:text-white"
          }`}
        >
          <Clock className="h-3.5 w-3.5" />
          <span>{t.scheduleTabAnime}</span>
        </button>

        <button
          type="button"
          onClick={() => setTab("series")}
          className={`inline-flex cursor-pointer items-center gap-2 rounded-xl px-4 py-2.5 font-display text-xs font-bold transition-colors ${
            tab === "series"
              ? "bg-[#F59E0B] text-[#090B12]"
              : "yozora-panel text-[#D5DCF0] hover:text-white"
          }`}
        >
          <Tv className="h-3.5 w-3.5" />
          <span>{t.scheduleTabSeries}</span>
          {cinemaSchedule && cinemaSchedule.upcomingSeries.length > 0 && (
            <span className="rounded bg-black/25 px-1.5 py-0.5 font-mono text-[10.5px]">
              {cinemaSchedule.upcomingSeries.length}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => setTab("movies")}
          className={`inline-flex cursor-pointer items-center gap-2 rounded-xl px-4 py-2.5 font-display text-xs font-bold transition-colors ${
            tab === "movies"
              ? "bg-[#F59E0B] text-[#090B12]"
              : "yozora-panel text-[#D5DCF0] hover:text-white"
          }`}
        >
          <Film className="h-3.5 w-3.5" />
          <span>{t.scheduleTabMovies}</span>
          {cinemaSchedule && cinemaSchedule.upcomingMovies.length > 0 && (
            <span className="rounded bg-black/25 px-1.5 py-0.5 font-mono text-[10.5px]">
              {cinemaSchedule.upcomingMovies.length}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => setTab("manga")}
          className={`inline-flex cursor-pointer items-center gap-2 rounded-xl px-4 py-2.5 font-display text-xs font-bold transition-colors ${
            tab === "manga"
              ? "bg-[#10B981] text-[#06120E]"
              : "yozora-panel text-[#D5DCF0] hover:text-white"
          }`}
        >
          <BookOpen className="h-3.5 w-3.5" />
          <span>
            {lang === "pt-BR" ? "Mangás Acompanhados" : "Tracked Manga"}
          </span>
          {mangaTotalSaved > 0 && (
            <span className="rounded bg-black/25 px-1.5 py-0.5 font-mono text-[10.5px]">
              {mangaTotalSaved.toLocaleString(lang === "pt-BR" ? "pt-BR" : "en-US")}
            </span>
          )}
        </button>
      </div>

      {tab === "anime" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            {["Todos", ...WEEKDAY_ORDER].map((day) => {
              const isToday = day === todayPt;
              const active = selectedDay === day;
              const dayLabel =
                day === "Todos"
                  ? t.wholeWeek
                  : (localizeWeekday(day, lang) ?? day).split("-")[0];

              return (
                <button
                  key={day}
                  type="button"
                  onClick={() => setSelectedDay(day)}
                  className={`anime-tab-chip cursor-pointer px-3.5 py-2 text-xs font-semibold ${
                    active
                      ? "bg-[#FF2E63] text-white"
                      : "yozora-panel text-[#D5DCF0] hover:text-white"
                  }`}
                >
                  <span>{dayLabel}</span>
                  {isToday && (
                    <span className="ml-1.5 rounded bg-white/20 px-1.5 py-0.5 text-[10px] font-bold text-white">
                      {t.todayBadge}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          {loadingAnime ? (
            <div className="yozora-stage flex items-center justify-center gap-3 rounded-2xl p-12 text-sm text-[#D5DCF0]">
              <Loader2 className="h-5 w-5 animate-spin text-[#FF2E63]" />
              <span>
                {lang === "pt-BR"
                  ? "Sincronizando horários da temporada..."
                  : "Syncing broadcast times..."}
              </span>
            </div>
          ) : (
            <div className="space-y-6">
              {visibleGroups.map((group) => {
                const isToday = group.weekday === todayPt;
                const groupTitle =
                  localizeWeekday(group.weekday, lang) ?? group.weekday;

                return (
                  <section
                    key={group.weekday}
                    className="yozora-stage space-y-4 rounded-2xl p-5 sm:p-6"
                  >
                    <div className="flex items-center gap-3 border-b border-white/[0.1] pb-3">
                      <h2 className="font-display text-lg font-bold text-white">
                        {groupTitle}
                      </h2>
                      {isToday && (
                        <span className="anime-tab-chip bg-[#FF2E63] px-2.5 py-0.5 text-xs font-semibold text-white">
                          {t.airingTodayBadge}
                        </span>
                      )}
                      <span className="ml-auto font-mono text-xs text-[#9DA6C2]">
                        {group.items.length}{" "}
                        {lang === "en" ? "anime" : "animes"}
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
                      {group.items.map((anime) => {
                        const cardTitle =
                          lang === "en" && anime.titleEnglish
                            ? anime.titleEnglish
                            : anime.titleRomaji;

                        return (
                          <button
                            key={anime.anilistId}
                            type="button"
                            onClick={() =>
                              onSelectAnime(seasonalToCatalogItem(anime))
                            }
                            className="yozora-panel group flex cursor-pointer items-center gap-3.5 rounded-xl p-3 text-left transition-colors hover:border-[#FF2E63]/65"
                          >
                            <img
                              src={toCachedCoverUrl(anime.coverUrl, {
                                title: cardTitle,
                                kind: "anime",
                              })}
                              alt={cardTitle}
                              loading="lazy"
                              decoding="async"
                              className="h-22 w-16 shrink-0 rounded-lg bg-[#101526] object-cover"
                            />
                            <div className="min-w-0 flex-1 space-y-1">
                              <div className="flex items-center gap-2 text-xs">
                                {anime.airingTimeBrt && (
                                  <span className="inline-flex items-center gap-1 rounded bg-[#FF2E63]/20 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#FF9EB5]">
                                    <Clock className="h-3 w-3" />
                                    {anime.airingTimeBrt}
                                  </span>
                                )}
                                {anime.score && (
                                  <span className="inline-flex items-center gap-1 font-mono text-[11px] text-[#F8F9FC]">
                                    <Star className="h-3 w-3 fill-[#FBBF24] text-[#FBBF24]" />
                                    {anime.score}
                                  </span>
                                )}
                              </div>

                              <h3 className="line-clamp-2 font-display text-sm font-bold text-white group-hover:text-[#FF6B8B]">
                                {cardTitle}
                              </h3>

                              <div className="flex items-center gap-2 text-xs text-[#9DA6C2]">
                                {anime.nextEpisode && (
                                  <span className="font-mono text-[#F8F9FC]">
                                    EP {anime.nextEpisode}
                                  </span>
                                )}
                                {anime.studio && (
                                  <span className="truncate">
                                    · {anime.studio}
                                  </span>
                                )}
                              </div>
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  </section>
                );
              })}
            </div>
          )}
        </>
      )}

      {tab === "series" &&
        renderCinemaScheduleGrid(
          cinemaSchedule?.upcomingSeries ?? [],
          lang === "pt-BR"
            ? "Nenhum episódio futuro encontrado nas séries populares ou acompanhadas no momento."
            : "No upcoming TV series episodes found right now.",
        )}

      {tab === "movies" &&
        renderCinemaScheduleGrid(
          cinemaSchedule?.upcomingMovies ?? [],
          lang === "pt-BR"
            ? "Nenhum lançamento futuro de filme encontrado no momento."
            : "No upcoming movie releases found right now.",
        )}

      {tab === "manga" && (
        <div className="space-y-4">
          {/* Multi-Alias Search + Status Filters + Live Check Bar for ALL Saved Mangas */}
          <div className="yozora-stage flex flex-col gap-3 rounded-xl px-4 py-3.5 lg:flex-row lg:items-center lg:justify-between">
            <div className="relative flex-1 max-w-md">
              <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-[#9DA6C2]" />
              <input
                type="text"
                value={mangaSearch}
                onChange={(e) => {
                  setMangaSearch(e.target.value);
                  setMangaPage(1);
                }}
                placeholder={
                  lang === "pt-BR"
                    ? "Buscar em todos os mangás salvos (qualquer nome / alias)..."
                    : "Search all saved manga (any alternate title / alias)..."
                }
                className="h-9 w-full rounded-lg border border-white/15 bg-[#090C16]/90 pr-8 pl-9 text-xs text-white placeholder-[#858EA8] focus:border-[#10B981]"
              />
              {mangaSearch && (
                <button
                  type="button"
                  aria-label={t.clearSearch}
                  onClick={() => {
                    setMangaSearch("");
                    setMangaPage(1);
                  }}
                  className="absolute top-1/2 right-2 -translate-y-1/2 cursor-pointer text-[#9DA6C2] hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-1.5">
              {[
                { id: "all", pt: "Todos", en: "All" },
                { id: "unread", pt: "Faltam caps", en: "Unread" },
                { id: "caught_up", pt: "Em dia", en: "Caught up" },
                { id: "watching", pt: "Lendo", en: "Reading" },
                { id: "completed", pt: "Concluídos", en: "Completed" },
              ].map((st) => (
                <button
                  key={st.id}
                  type="button"
                  onClick={() => {
                    setMangaStatusFilter(st.id);
                    setMangaPage(1);
                  }}
                  className={`h-8 cursor-pointer rounded-lg px-2.5 text-xs font-bold transition-colors ${
                    mangaStatusFilter === st.id
                      ? "bg-[#10B981] text-[#06120E]"
                      : "bg-white/[0.06] text-[#C5CBE0] hover:text-white"
                  }`}
                >
                  {lang === "pt-BR" ? st.pt : st.en}
                </button>
              ))}

              <button
                type="button"
                disabled={loadingManga}
                onClick={() =>
                  void loadMangaUpdates(
                    mangaPage,
                    true,
                    mangaSearch,
                    mangaStatusFilter,
                  )
                }
                className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[#10B981]/40 bg-[#10B981]/15 px-3 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/25 disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${loadingManga ? "animate-spin" : ""}`}
                />
                <span>
                  {lang === "pt-BR"
                    ? "Checar Novos Caps (Pág.)"
                    : "Check Live Updates (Page)"}
                </span>
              </button>

              <span className="ml-1 font-mono text-xs text-[#9DA6C2]">
                {mangaTotalMatched.toLocaleString(
                  lang === "pt-BR" ? "pt-BR" : "en-US",
                )}{" "}
                /{" "}
                {mangaTotalSaved.toLocaleString(
                  lang === "pt-BR" ? "pt-BR" : "en-US",
                )}
              </span>
            </div>
          </div>

          {loadingManga && mangaUpdates.length === 0 ? (
            <div className="yozora-stage flex items-center justify-center gap-3 rounded-2xl p-12 text-sm text-[#D5DCF0]">
              <Loader2 className="h-5 w-5 animate-spin text-[#10B981]" />
              <span>
                {lang === "pt-BR"
                  ? "Verificando novos capítulos e capas oficiais dos seus mangás acompanhados..."
                  : "Checking new chapters and official covers for your tracked manga..."}
              </span>
            </div>
          ) : mangaUpdates.length === 0 ? (
            <div className="yozora-stage rounded-2xl p-12 text-center text-sm text-[#C5CBE0]">
              {mangaSearch.trim()
                ? lang === "pt-BR"
                  ? "Nenhum mangá salvo encontrado para esta busca (mesmo verificando nomes alternativos)."
                  : "No saved manga matched this search (including alternate titles)."
                : lang === "pt-BR"
                  ? "Favorite ou comece a ler qualquer Mangá/Manhwa (ou importe seu backup do Mihon) para acompanhar todos os lançamentos aqui!"
                  : "Favorite or start reading any Manga/Manhwa (or import your Mihon backup) to track all releases here!"}
            </div>
          ) : (
            <>
              <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
                {mangaUpdates.map((m) => {
                  const statusBadgeColor =
                    m.rawStatus === "FINISHED"
                      ? "bg-[#10B981]/20 text-[#6EE7B7]"
                      : m.rawStatus === "HIATUS"
                        ? "bg-[#F59E0B]/20 text-[#FDE68A]"
                        : "bg-[#38BDF8]/20 text-[#7DD3FC]";
                  const cachedImg = toCachedCoverUrl(m.coverUrl, {
                    title: m.title,
                    kind: "manga",
                    key: m.entryKey,
                  });
                  return (
                    <button
                      key={m.entryKey}
                      type="button"
                      onClick={() =>
                        onSelectManga?.({
                          id: m.entryKey,
                          anilistId: m.anilistId,
                          malId: null,
                          title: m.title,
                          titleEnglish: m.title,
                          titleNative: null,
                          coverUrl: m.coverUrl,
                          bannerUrl: null,
                          synopsis: null,
                          score: null,
                          country: "KR",
                          kindLabelPt: "Mangá / Manhwa",
                          kindLabelEn: "Manga / Manhwa",
                          statusPt: m.statusPt,
                          statusEn: m.statusEn,
                          rawStatus: m.rawStatus,
                          totalChapters: m.totalChapters,
                          genres: m.genres,
                          author: null,
                          sourceHint: m.sourceName,
                          sourceUrl: m.sourceUrl,
                        })
                      }
                      className="yozora-panel group flex cursor-pointer items-center gap-3.5 rounded-xl p-3 text-left transition-colors hover:border-[#10B981]/65"
                    >
                      {cachedImg && !brokenCovers.has(m.entryKey) ? (
                        <img
                          src={cachedImg}
                          alt={m.title}
                          loading="lazy"
                          decoding="async"
                          onError={() =>
                            setBrokenCovers((prev) => {
                              const next = new Set(prev);
                              next.add(m.entryKey);
                              return next;
                            })
                          }
                          className="h-22 w-16 shrink-0 rounded-lg bg-[#101526] object-cover"
                        />
                      ) : (
                        <div className="flex h-22 w-16 shrink-0 items-center justify-center rounded-lg bg-[#101526] text-[#858EA8]">
                          <BookOpen className="h-5 w-5" />
                        </div>
                      )}
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                          <span
                            className={`rounded px-2 py-0.5 font-bold ${statusBadgeColor}`}
                          >
                            {lang === "pt-BR" ? m.statusPt : m.statusEn}
                          </span>
                          {m.newChaptersCount > 0 ? (
                            <span className="rounded bg-[#10B981] px-2 py-0.5 font-mono font-bold text-[#06120E]">
                              +{m.newChaptersCount}{" "}
                              {lang === "pt-BR" ? "faltando" : "unread"}
                            </span>
                          ) : (
                            <span className="rounded bg-white/10 px-2 py-0.5 font-mono text-[#C5CBE0]">
                              {lang === "pt-BR" ? "Em dia" : "Caught up"}
                            </span>
                          )}
                          {m.isFavorite && (
                            <Heart className="h-3 w-3 fill-[#FF2E63] text-[#FF2E63]" />
                          )}
                        </div>
                        <h3 className="line-clamp-2 font-display text-sm font-bold text-white group-hover:text-[#6EE7B7]">
                          {m.title}
                        </h3>
                        <div className="flex flex-wrap items-center gap-2 text-[11px] text-[#9DA6C2]">
                          <span className="font-mono text-[#E2E6F3]">
                            {lang === "pt-BR" ? "Lidos:" : "Read:"} {m.readCount}
                            {m.totalChapters ? `/${m.totalChapters}` : ""}
                          </span>
                          {m.latestChapterLabel && (
                            <span className="truncate text-[#6EE7B7]">
                              · {m.latestChapterLabel}
                            </span>
                          )}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>

              <PaginationBar
                lang={lang}
                page={mangaPage}
                hasNextPage={mangaHasNextPage}
                loading={loadingManga}
                maxPages={Math.max(1, Math.ceil(mangaTotalMatched / 24))}
                accent="emerald"
                onChangePage={(p) => {
                  setMangaPage(p);
                  window.scrollTo({ top: 0, behavior: "smooth" });
                }}
              />
            </>
          )}
        </div>
      )}
    </div>
  );
}
