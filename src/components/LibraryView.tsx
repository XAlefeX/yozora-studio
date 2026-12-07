import { useCallback, useEffect, useState } from "react";
import {
  ArrowDownWideNarrow,
  ArrowUpNarrowWide,
  BookOpen,
  CheckCircle2,
  Clapperboard,
  Cloud,
  Compass,
  Heart,
  Image as ImageIcon,
  ListPlus,
  Loader2,
  Search,
  Star,
  Trash2,
} from "lucide-react";
import {
  localizeMediaKind,
  localizeSystemListName,
  uiCopy,
  type AppLanguage,
} from "../lib/i18n";
import {
  loadLibraryViewPrefs,
  saveLibraryViewPrefs,
  type LibraryViewPrefs,
} from "../lib/studioSettings";
import { listen } from "@tauri-apps/api/event";
import { api, isTauriRuntime } from "../lib/tauri";
import type {
  CustomList,
  LibraryEntry,
  LibrarySettings,
  LibraryStatsSummary,
} from "../types/anime";
import { LivingCover } from "./LivingCover";
import { PaginationBar } from "./PaginationBar";

interface LibraryViewProps {
  lang: AppLanguage;
  searchQuery: string;
  livingCovers: boolean;
  customLists: CustomList[];
  settings: LibrarySettings;
  stats: LibraryStatsSummary;
  cloudAccountsCount: number;
  onRefreshLibraryState: () => Promise<void>;
  onUpdateSettings: (next: LibrarySettings) => Promise<void>;
  onOpenEntry: (entry: LibraryEntry) => void;
  onOpenCloudSettings: () => void;
  onToast: (
    title: string,
    desc?: string,
    tone?: "info" | "success" | "error",
  ) => void;
}

function isPendingUnread(entry: LibraryEntry): boolean {
  const tot = entry.totalUnits;
  if (!tot || tot <= 0) return false;
  if (entry.watchStatus === "completed") return false;
  return Math.max(tot - entry.completedUnits.length, 0) > 0;
}

export function LibraryView({
  lang,
  searchQuery,
  livingCovers,
  customLists,
  settings,
  stats,
  cloudAccountsCount,
  onRefreshLibraryState,
  onUpdateSettings,
  onOpenEntry,
  onOpenCloudSettings,
  onToast,
}: LibraryViewProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";

  // Persisted filters & sort state — NEVER resets when switching tabs or restarting!
  const [prefs, setPrefs] = useState<LibraryViewPrefs>(() =>
    loadLibraryViewPrefs(),
  );
  const updatePrefs = useCallback(
    (patch: Partial<LibraryViewPrefs>) => {
      setPrefs((prev) => {
        const next = { ...prev, ...patch };
        saveLibraryViewPrefs(next);
        return next;
      });
      setPage(1);
    },
    [],
  );

  const { mediaKind, activeListId, statusFilter, sortBy, sortDir } = prefs;

  const [localSearch, setLocalSearch] = useState<string>("");
  const [debouncedLocalSearch, setDebouncedLocalSearch] = useState<string>("");
  const [page, setPage] = useState(1);

  useEffect(() => {
    const id = window.setTimeout(() => {
      setDebouncedLocalSearch(localSearch.trim());
    }, 220);
    return () => window.clearTimeout(id);
  }, [localSearch]);

  const effectiveSearch = debouncedLocalSearch || searchQuery.trim();

  const [entries, setEntries] = useState<LibraryEntry[]>([]);
  const [totalMatched, setTotalMatched] = useState(0);
  const [hasNextPage, setHasNextPage] = useState(false);
  const [loadingEntries, setLoadingEntries] = useState(false);

  const [newListName, setNewListName] = useState("");
  const [creatingList, setCreatingList] = useState(false);
  const [repairingCovers, setRepairingCovers] = useState(false);
  const [brokenCoverKeys, setBrokenCoverKeys] = useState<Set<string>>(
    () => new Set(),
  );

  const loadEntries = useCallback(async () => {
    setLoadingEntries(true);
    try {
      const res = await api.libraryQueryEntries({
        mediaKind: mediaKind !== "all" ? mediaKind : undefined,
        listId: activeListId !== "all" ? activeListId : undefined,
        watchStatus: statusFilter !== "all" ? statusFilter : undefined,
        search: effectiveSearch || undefined,
        sortBy,
        sortDir,
        page,
        perPage: 36,
      });
      setEntries(res.items);
      setTotalMatched(res.totalMatched);
      setHasNextPage(res.hasNextPage);
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setLoadingEntries(false);
    }
  }, [
    mediaKind,
    activeListId,
    statusFilter,
    effectiveSearch,
    sortBy,
    sortDir,
    page,
    onToast,
    t.errorTitle,
  ]);

  useEffect(() => {
    void loadEntries();
  }, [loadEntries]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void listen("library-covers-repaired", () => {
      if (!active) return;
      setBrokenCoverKeys(new Set());
      void onRefreshLibraryState();
      void loadEntries();
    }).then((fn) => {
      if (active) unlisten = fn;
      else fn();
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [loadEntries, onRefreshLibraryState]);

  useEffect(() => {
    setPage(1);
  }, [effectiveSearch]);

  const handleCreateList = async (e: React.FormEvent) => {
    e.preventDefault();
    const nm = newListName.trim();
    if (!nm) return;
    setCreatingList(true);
    try {
      await api.libraryCreateList(nm);
      setNewListName("");
      await onRefreshLibraryState();
      onToast(pt ? "Lista criada!" : "List created!", nm, "success");
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setCreatingList(false);
    }
  };

  const handleDeleteList = async (listId: string) => {
    try {
      await api.libraryDeleteList(listId);
      if (activeListId === listId) updatePrefs({ activeListId: "all" });
      await onRefreshLibraryState();
      void loadEntries();
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    }
  };

  const handleRepairLibraryCovers = async () => {
    setRepairingCovers(true);
    try {
      const rep = await api.libraryRepairCovers(1200);
      setBrokenCoverKeys(new Set());
      await onRefreshLibraryState();
      await loadEntries();
      onToast(
        pt ? "Capas HD oficiais atualizadas!" : "Official HD covers repaired!",
        pt
          ? `${rep.repaired} reparadas · ${rep.alreadyOfficial} capas oficiais no total`
          : `${rep.repaired} repaired · ${rep.alreadyOfficial} official covers total`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setRepairingCovers(false);
    }
  };

  const renderEntryCard = (entry: LibraryEntry, idx: number) => {
    const done = entry.completedUnits.length;
    const tot = entry.totalUnits;
    const rem = tot && tot > 0 ? Math.max(tot - done, 0) : null;
    const KindIcon =
      entry.mediaKind === "manga"
        ? BookOpen
        : entry.mediaKind === "anime"
          ? Compass
          : Clapperboard;
    return (
      <div
        key={entry.entryKey}
        className="group relative flex flex-col text-left"
      >
        <button
          type="button"
          onClick={async (ev) => {
            ev.stopPropagation();
            try {
              await api.libraryRemoveEntry(entry.entryKey);
              await onRefreshLibraryState();
              await loadEntries();
              onToast(
                pt ? "Removido da biblioteca" : "Removed from library",
                entry.title,
                "info",
              );
            } catch (err) {
              onToast(t.errorTitle, String(err), "error");
            }
          }}
          title={pt ? "Remover da lista/biblioteca" : "Remove from library"}
          className="absolute top-2 right-2 z-20 flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-red-400/50 bg-[#0A0E1B]/90 text-red-300 opacity-0 shadow-lg transition-opacity group-hover:opacity-100 hover:bg-red-500 hover:text-white"
        >
          <Trash2 className="h-3.5 w-3.5" />
        </button>

        <button
          type="button"
          onClick={() => onOpenEntry(entry)}
          className="flex cursor-pointer flex-col text-left active:scale-[0.98]"
        >
          <div className="anime-poster-frame aspect-[2/3] w-full overflow-hidden bg-[#101526] ring-1 ring-white/15 group-hover:ring-[#38BDF8]">
            {(entry.coverUrl || entry.mediaKind === "manga") &&
            !brokenCoverKeys.has(entry.entryKey) ? (
              <LivingCover
                src={entry.coverUrl}
                alt={entry.title}
                mediaKind={entry.mediaKind}
                enabled={livingCovers}
                genres={entry.genres}
                seedKey={entry.entryKey}
                loading={idx < 12 ? "eager" : "lazy"}
                onError={() =>
                  setBrokenCoverKeys((prev) => {
                    const next = new Set(prev);
                    next.add(entry.entryKey);
                    return next;
                  })
                }
              />
            ) : (
              <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-gradient-to-b from-[#131B31] to-[#090D1A] p-3 text-center text-[#858EA8]">
                <KindIcon className="h-7 w-7 text-[#38BDF8]/65" />
                <span className="line-clamp-3 text-xs font-medium text-[#C5CBE0]">
                  {entry.title}
                </span>
              </div>
            )}
            <div className="pointer-events-none absolute inset-x-0 bottom-0 h-24 bg-gradient-to-t from-[#060811]/95 via-[#060811]/55 to-transparent" />
            <div className="absolute inset-x-2 top-2 flex items-center justify-between gap-1">
              <span className="rounded bg-[#070A14]/90 px-1.5 py-0.5 text-[10px] font-bold uppercase text-[#E2E6F3] ring-1 ring-white/15">
                {localizeMediaKind(entry.mediaKind, lang)}
              </span>
              <div className="flex items-center gap-1 transition-opacity group-hover:opacity-0">
                {entry.userRating && (
                  <span className="inline-flex items-center gap-0.5 rounded bg-[#070A14]/90 px-1.5 py-0.5 font-mono text-[10px] font-bold text-[#FBBF24]">
                    <Star className="h-2.5 w-2.5 fill-[#FBBF24]" />
                    {entry.userRating}
                  </span>
                )}
                {entry.isFavorite && (
                  <span className="rounded bg-[#FF2E63] p-1 text-white">
                    <Heart className="h-2.5 w-2.5 fill-white" />
                  </span>
                )}
              </div>
            </div>

            <div className="absolute inset-x-2 bottom-2 flex flex-wrap items-center gap-1">
              <span
                className={`inline-block max-w-full truncate rounded-md border px-2 py-0.5 font-mono text-[10.5px] font-bold ${
                  rem !== null && rem > 0 && entry.watchStatus !== "completed"
                    ? "border-[#F59E0B]/45 bg-[#191206]/95 text-[#FDE68A]"
                    : "border-white/15 bg-[#070A14]/92 text-[#6EE7B7]"
                }`}
              >
                {done}
                {tot ? `/${tot}` : ""}
                {rem !== null && rem > 0 && entry.watchStatus !== "completed"
                  ? pt
                    ? ` · ${rem} não lido${rem === 1 ? "" : "s"}`
                    : ` · ${rem} unread`
                  : entry.watchStatus === "completed" || rem === 0
                    ? pt
                      ? " · Concluído"
                      : " · Completed"
                    : ""}
              </span>
            </div>
          </div>
          <h3 className="mt-2 line-clamp-2 font-display text-[13px] font-semibold text-white group-hover:text-[#7DD3FC]">
            {entry.title}
          </h3>
          {entry.sourceName && (
            <span className="truncate text-[11px] text-[#858EA8]">
              {entry.sourceName}
            </span>
          )}
        </button>
      </div>
    );
  };

  // When sorting by "unread", visually separate pending unread titles from completed/caught-up ones!
  const unreadPendingEntries =
    sortBy === "unread" ? entries.filter(isPendingUnread) : [];
  const completedOrOtherEntries =
    sortBy === "unread" ? entries.filter((e) => !isPendingUnread(e)) : [];
  const splitUnreadView =
    sortBy === "unread" &&
    unreadPendingEntries.length > 0 &&
    completedOrOtherEntries.length > 0;

  return (
    <div className="space-y-6">
      <section className="yozora-stage rounded-2xl p-5 sm:p-7">
        {/* Clean Header */}
        <div className="flex flex-wrap items-start justify-between gap-4 border-b border-white/10 pb-5">
          <div>
            <h1 className="font-display text-2xl font-extrabold text-white sm:text-3xl">
              {pt ? "Favoritos e Listas Salvas" : "Favorites & Saved Lists"}
            </h1>
            <p className="mt-1 text-xs text-[#9DA6C2]">
              {pt
                ? "Acompanhe Animes, Filmes, Séries e Mangás — seus filtros e ordenação ficam salvos automaticamente."
                : "Track Anime, Movies, Series, and Manga — your filters and sort preferences are automatically saved."}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() =>
                void onUpdateSettings({
                  ...settings,
                  autoSaveProgress: !settings.autoSaveProgress,
                })
              }
              className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border px-3 text-xs font-bold ${
                settings.autoSaveProgress
                  ? "border-[#10B981]/45 bg-[#10B981]/15 text-[#6EE7B7]"
                  : "border-white/15 bg-[#0D1325] text-[#C5CBE0]"
              }`}
            >
              <CheckCircle2 className="h-3.5 w-3.5" />
              <span>
                {settings.autoSaveProgress ? t.autoSaveOn : t.autoSaveOff}
              </span>
            </button>

            <button
              type="button"
              onClick={onOpenCloudSettings}
              className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border border-[#38BDF8]/40 bg-[#38BDF8]/12 px-3 text-xs font-bold text-[#7DD3FC] hover:bg-[#38BDF8]/22"
            >
              <Cloud className="h-3.5 w-3.5" />
              <span>
                {pt
                  ? `Nuvem & Mihon (${cloudAccountsCount})`
                  : `Cloud & Mihon (${cloudAccountsCount})`}
              </span>
            </button>
          </div>
        </div>

        {/* Compact Summary KPI Strip */}
        <div className="mt-4 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-6">
          {[
            {
              label: pt ? "Total Salvo" : "Total Saved",
              val: stats.totalEntries,
              color: "text-white",
            },
            {
              label: pt ? "Favoritos" : "Favorites",
              val: stats.totalFavorites,
              color: "text-[#FF6B8B]",
            },
            {
              label: pt ? "Animes" : "Anime",
              val: stats.animeCount,
              color: "text-[#FF2E63]",
            },
            {
              label: pt ? "Filmes & Séries" : "Movies & TV",
              val: stats.movieCount + stats.seriesCount,
              color: "text-[#FBBF24]",
            },
            {
              label: pt ? "Mangás / Manhwa" : "Manga / Manhwa",
              val: stats.mangaCount,
              color: "text-[#6EE7B7]",
            },
            {
              label: pt ? "EPs / Caps Lidos" : "Units Done",
              val: stats.totalUnitsCompleted,
              color: "text-[#38BDF8]",
            },
          ].map((kpi) => (
            <div
              key={kpi.label}
              className="rounded-xl border border-white/10 bg-[#0B1020]/80 px-3.5 py-2.5"
            >
              <div className={`font-mono text-xl font-extrabold ${kpi.color}`}>
                {kpi.val.toLocaleString(pt ? "pt-BR" : "en-US")}
              </div>
              <div className="text-[11px] font-medium text-[#9DA6C2]">
                {kpi.label}
              </div>
            </div>
          ))}
        </div>

        {/* Custom Lists + New List Input */}
        <div className="mt-6 space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                onClick={() => updatePrefs({ activeListId: "all" })}
                className={`h-8 cursor-pointer rounded-lg px-3 text-xs font-bold ${
                  activeListId === "all"
                    ? "bg-[#38BDF8] text-[#060912]"
                    : "border border-white/12 bg-[#0D1325] text-[#C5CBE0] hover:text-white"
                }`}
              >
                {pt ? "Tudo" : "All"}
              </button>
              {customLists.map((lst) => {
                const active = activeListId === lst.id;
                return (
                  <div key={lst.id} className="inline-flex items-center">
                    <button
                      type="button"
                      onClick={() => updatePrefs({ activeListId: lst.id })}
                      className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-xs font-bold ${
                        active
                          ? "bg-[#38BDF8] text-[#060912]"
                          : "border border-white/12 bg-[#0D1325] text-[#C5CBE0] hover:text-white"
                      }`}
                    >
                      <span>{localizeSystemListName(lst, lang)}</span>
                    </button>
                    {!lst.system && (
                      <button
                        type="button"
                        onClick={() => void handleDeleteList(lst.id)}
                        title={pt ? "Excluir lista" : "Delete list"}
                        className="ml-0.5 flex h-6 w-6 cursor-pointer items-center justify-center rounded text-[#858EA8] hover:text-red-400"
                      >
                        <Trash2 className="h-3 w-3" />
                      </button>
                    )}
                  </div>
                );
              })}
            </div>

            <form
              onSubmit={handleCreateList}
              className="flex items-center gap-1.5"
            >
              <input
                type="text"
                value={newListName}
                onChange={(e) => setNewListName(e.target.value)}
                placeholder={
                  pt ? "Criar lista personalizada..." : "New custom list..."
                }
                className="h-8 w-48 rounded-lg border border-white/15 bg-[#070B16] px-2.5 text-xs text-white placeholder-[#7C85A0]"
              />
              <button
                type="submit"
                disabled={creatingList}
                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg bg-[#38BDF8] px-3 text-xs font-bold text-[#060912] hover:brightness-110"
              >
                <ListPlus className="h-3.5 w-3.5" />
                <span>{pt ? "Criar" : "Create"}</span>
              </button>
            </form>
          </div>

          {/* Media Kind, Multi-Alias Search, Status & Persisted Sort Controls */}
          <div className="flex flex-wrap items-center justify-between gap-3 border-y border-white/10 py-3">
            <div className="flex flex-wrap items-center gap-1.5">
              {[
                { id: "all", label: pt ? "Todas Mídias" : "All Media" },
                { id: "anime", label: pt ? "Animes" : "Anime" },
                { id: "movie", label: pt ? "Filmes" : "Movies" },
                { id: "series", label: pt ? "Séries" : "TV Series" },
                {
                  id: "manga",
                  label: pt ? "Mangás / Manhwas" : "Manga / Manhwa",
                },
              ].map((mk) => (
                <button
                  key={mk.id}
                  type="button"
                  onClick={() => updatePrefs({ mediaKind: mk.id })}
                  className={`h-8 cursor-pointer rounded-lg px-3 text-xs font-semibold ${
                    mediaKind === mk.id
                      ? "bg-[#FF2E63] text-white"
                      : "bg-white/[0.06] text-[#C5CBE0] hover:text-white"
                  }`}
                >
                  {mk.label}
                </button>
              ))}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <div className="relative">
                <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[#858EA8]" />
                <input
                  type="text"
                  value={localSearch}
                  onChange={(e) => setLocalSearch(e.target.value)}
                  placeholder={
                    pt
                      ? "Buscar salvos (nomes alternativos)..."
                      : "Search saved (alternate titles)..."
                  }
                  className="h-8 w-52 rounded-lg border border-white/15 bg-[#070B16] pr-3 pl-8 text-xs text-white placeholder-[#7C85A0] focus:border-[#38BDF8] focus:outline-none sm:w-60"
                />
              </div>

              {stats.mangaCount > 0 && (
                <button
                  type="button"
                  disabled={repairingCovers}
                  onClick={() => void handleRepairLibraryCovers()}
                  title={
                    pt
                      ? "Substitui capas antigas/quebradas por capas HD oficiais"
                      : "Replace unofficial covers with permanent HD official covers"
                  }
                  className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[#10B981]/35 bg-[#10B981]/12 px-2.5 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/22 disabled:opacity-50"
                >
                  {repairingCovers ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <ImageIcon className="h-3.5 w-3.5" />
                  )}
                  <span className="hidden sm:inline">
                    {pt ? "Capas HD" : "HD Covers"}
                  </span>
                </button>
              )}

              <select
                value={statusFilter}
                onChange={(e) => updatePrefs({ statusFilter: e.target.value })}
                className="h-8 cursor-pointer rounded-lg border border-white/15 bg-[#0B1020] px-2.5 text-xs font-semibold text-[#E2E6F3]"
              >
                <option value="all">
                  {pt ? "Todos os status" : "All statuses"}
                </option>
                <option value="watching">{t.statusWatching}</option>
                <option value="completed">{t.statusCompleted}</option>
                <option value="plan_to">{t.statusPlanTo}</option>
                <option value="on_hold">{t.statusOnHold}</option>
                <option value="dropped">{t.statusDropped}</option>
              </select>

              <div className="flex items-center gap-1">
                <select
                  value={sortBy}
                  onChange={(e) => {
                    const next = e.target.value as LibraryViewPrefs["sortBy"];
                    updatePrefs({
                      sortBy: next,
                      sortDir: next === "title" ? "asc" : sortDir,
                    });
                  }}
                  aria-label={pt ? "Ordenar lista por" : "Sort list by"}
                  className={`h-8 cursor-pointer rounded-lg border px-2.5 text-xs font-semibold ${
                    sortBy === "unread"
                      ? "border-[#F59E0B]/55 bg-[#F59E0B]/15 text-[#FDE68A]"
                      : "border-white/15 bg-[#0B1020] text-[#E2E6F3]"
                  }`}
                >
                  <option value="recent">
                    {pt ? "Ordenar: Recentes" : "Sort: Recent"}
                  </option>
                  <option value="unread">
                    {pt
                      ? "Ordenar: Não lidos / Faltantes"
                      : "Sort: Unread Count"}
                  </option>
                  <option value="completed">
                    {pt
                      ? "Ordenar: Mais lidos / assistidos"
                      : "Sort: Most Read / Watched"}
                  </option>
                  <option value="total">
                    {pt
                      ? "Ordenar: Total de caps / EPs"
                      : "Sort: Total Chapters / EPs"}
                  </option>
                  <option value="title">
                    {pt ? "Ordenar: Título (A–Z)" : "Sort: Title (A–Z)"}
                  </option>
                  <option value="rating">
                    {pt ? "Ordenar: Minha Nota" : "Sort: My Rating"}
                  </option>
                </select>

                <button
                  type="button"
                  onClick={() =>
                    updatePrefs({
                      sortDir: sortDir === "desc" ? "asc" : "desc",
                    })
                  }
                  title={
                    sortDir === "asc"
                      ? pt
                        ? "Ordem Crescente (menor → maior). Clique para inverter."
                        : "Ascending order (lowest → highest). Click to flip."
                      : pt
                        ? "Ordem Decrescente (maior → menor). Clique para inverter."
                        : "Descending order (highest → lowest). Click to flip."
                  }
                  className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-white/15 bg-[#0B1020] px-2.5 text-xs font-bold text-[#7DD3FC] hover:border-[#38BDF8] hover:text-white"
                >
                  {sortDir === "asc" ? (
                    <>
                      <ArrowUpNarrowWide className="h-3.5 w-3.5" />
                      <span>{pt ? "Crescente" : "Asc"}</span>
                    </>
                  ) : (
                    <>
                      <ArrowDownWideNarrow className="h-3.5 w-3.5" />
                      <span>{pt ? "Decrescente" : "Desc"}</span>
                    </>
                  )}
                </button>
              </div>

              <span className="font-mono text-xs text-[#9DA6C2]">
                {totalMatched.toLocaleString(pt ? "pt-BR" : "en-US")}{" "}
                {pt ? "itens" : "items"}
              </span>
            </div>
          </div>

          {/* Entries Grid (with clear Unread vs Completed separation when sorting by unread!) */}
          {loadingEntries && entries.length === 0 ? (
            <div className="flex items-center justify-center py-16 text-sm text-[#9DA6C2]">
              <Loader2 className="mr-2 h-5 w-5 animate-spin text-[#38BDF8]" />
              <span>
                {pt ? "Carregando sua biblioteca..." : "Loading library..."}
              </span>
            </div>
          ) : entries.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-white/15 bg-[#080C18]/70 p-10 text-center">
              <p className="font-display text-base font-bold text-white">
                {pt
                  ? "Nenhum título salvo neste filtro ainda"
                  : "No saved items in this filter yet"}
              </p>
              <p className="mt-1 text-xs text-[#9DA6C2]">
                {pt
                  ? "Favorite qualquer Anime, Filme, Série ou Mangá — ou importe seu backup do Mihon nas Configurações."
                  : "Favorite any Anime, Movie, Series, or Manga — or import your Mihon backup in Settings."}
              </p>
              <button
                type="button"
                onClick={onOpenCloudSettings}
                className="mt-4 inline-flex h-9 cursor-pointer items-center gap-2 rounded-xl bg-[#38BDF8] px-4 text-xs font-bold text-[#060912]"
              >
                <Cloud className="h-3.5 w-3.5" />
                <span>
                  {pt
                    ? "Abrir Nuvem & Backup Mihon"
                    : "Open Cloud & Mihon Backup"}
                </span>
              </button>
            </div>
          ) : splitUnreadView ? (
            <div className="space-y-6">
              <div>
                <div className="mb-3 flex items-center gap-2 text-xs font-bold text-[#FDE68A]">
                  <span>
                    {pt
                      ? `Com capítulos/EPs não lidos (${unreadPendingEntries.length} nesta página)`
                      : `Pending Unread (${unreadPendingEntries.length} on this page)`}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                  {unreadPendingEntries.map((entry, idx) =>
                    renderEntryCard(entry, idx),
                  )}
                </div>
              </div>

              <div className="border-t border-white/10 pt-5">
                <div className="mb-3 flex items-center gap-2 text-xs font-bold text-[#6EE7B7]">
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  <span>
                    {pt
                      ? `Concluídos / Em dia (${completedOrOtherEntries.length} nesta página)`
                      : `Completed / Caught up (${completedOrOtherEntries.length} on this page)`}
                  </span>
                </div>
                <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                  {completedOrOtherEntries.map((entry, idx) =>
                    renderEntryCard(entry, idx + unreadPendingEntries.length),
                  )}
                </div>
              </div>
            </div>
          ) : (
            <div className="grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
              {entries.map((entry, idx) => renderEntryCard(entry, idx))}
            </div>
          )}

          <PaginationBar
            lang={lang}
            page={page}
            hasNextPage={hasNextPage}
            loading={loadingEntries}
            maxPages={Math.max(1, Math.ceil(totalMatched / 36))}
            accent="sky"
            onChangePage={(p) => {
              setPage(p);
              window.scrollTo({ top: 0, behavior: "smooth" });
            }}
          />
        </div>
      </section>
    </div>
  );
}
