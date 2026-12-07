import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  BookOpen,
  Check,
  CheckCheck,
  Download,
  ExternalLink,
  FolderDown,
  HardDrive,
  Loader2,
  RefreshCw,
  Search,
  Star,
  X,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { api, toCachedCoverUrl } from "../lib/tauri";
import type {
  CustomList,
  LibraryEntry,
  MangaChapterItem,
  MangaHubDetail,
  MangaMediaItem,
  OfflineCbzChapter,
  UpsertEntryInput,
} from "../types/anime";
import { LivingCover } from "./LivingCover";
import { normalizeMangaLookup } from "./MangaView";
import { MediaLibraryControls } from "./MediaLibraryControls";

interface MangaDetailModalProps {
  lang: AppLanguage;
  open: boolean;
  previewItem: MangaMediaItem | null;
  hub: MangaHubDetail | null;
  loading: boolean;
  error: string | null;
  livingCovers: boolean;
  libraryEntry: LibraryEntry | null;
  customLists: CustomList[];
  autoSave: boolean;
  onToggleAutoSave: (next: boolean) => void;
  onLibraryEntryUpdated: (entry: LibraryEntry) => void;
  onLibraryEntryRemoved?: (entryKey: string) => void;
  onCreateList: (name: string) => Promise<CustomList | null>;
  onClose: () => void;
  onRefresh: () => void;
  onSelectManga: (item: MangaMediaItem) => void;
  onOpenReader: (
    manga: MangaMediaItem,
    chapters: MangaChapterItem[],
    startIndex: number,
    entryInput: UpsertEntryInput,
  ) => void;
  onOpenExternal: (url: string) => void;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
}

export function MangaDetailModal({
  lang,
  open,
  previewItem,
  hub,
  loading,
  error,
  livingCovers,
  libraryEntry,
  customLists,
  autoSave,
  onToggleAutoSave,
  onLibraryEntryUpdated,
  onLibraryEntryRemoved,
  onCreateList,
  onClose,
  onRefresh,
  onSelectManga,
  onOpenReader,
  onOpenExternal,
  onToast,
}: MangaDetailModalProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";
  const [activeSourceId, setActiveSourceId] = useState<string | null>(null);
  const [chapterSearch, setChapterSearch] = useState("");
  const [downloadingCbzId, setDownloadingCbzId] = useState<string | null>(null);
  const [batchStarting, setBatchStarting] = useState(false);
  const [rangeFrom, setRangeFrom] = useState("");
  const [rangeTo, setRangeTo] = useState("");
  const [offlineChapters, setOfflineChapters] = useState<OfflineCbzChapter[]>([]);
  const [coverFailed, setCoverFailed] = useState(false);
  const [bannerFailed, setBannerFailed] = useState(false);
  const [proxiedCover, setProxiedCover] = useState<string | null>(null);

  const media = hub?.media ?? previewItem;

  useEffect(() => {
    setActiveSourceId(hub?.activeSourceId ?? hub?.sources[0]?.sourceId ?? null);
    setChapterSearch("");
    setRangeFrom("");
    setRangeTo("");
  }, [hub?.media.id, hub?.activeSourceId, hub?.sources]);

  useEffect(() => {
    if (!open || !media?.title) {
      setOfflineChapters([]);
      return;
    }
    let cancelled = false;
    void api
      .mangaFindOfflineChapters(media.title, hub?.synonyms ?? libraryEntry?.aliases)
      .then((list) => {
        if (!cancelled) setOfflineChapters(list);
      })
      .catch(() => {
        if (!cancelled) setOfflineChapters([]);
      });
    return () => {
      cancelled = true;
    };
  }, [open, media?.title, hub?.synonyms, libraryEntry?.aliases]);

  const offlineByUnitKey = useMemo(() => {
    const map = new Map<string, OfflineCbzChapter>();
    for (const oc of offlineChapters) {
      map.set(oc.unitKey, oc);
    }
    return map;
  }, [offlineChapters]);

  const offlineReaderChapters = useMemo<MangaChapterItem[]>(() => {
    return offlineChapters.map((oc) => ({
      id: `local_cbz:${oc.cbzPath}`,
      sourceId: "local_cbz",
      sourceName: "Offline CBZ",
      title: oc.title,
      chapterNumber: oc.chapterNumber,
      unitKey: oc.unitKey,
      url: oc.cbzPath,
      dateLabel: `Offline · ${oc.pageCount} ${pt ? "págs" : "pgs"}`,
    }));
  }, [offlineChapters, pt]);

  useEffect(() => {
    setCoverFailed(false);
    setBannerFailed(false);
    setProxiedCover(null);
  }, [media?.id, media?.coverUrl, media?.bannerUrl]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const activeSource = useMemo(() => {
    if (!hub || hub.sources.length === 0) return null;
    return (
      hub.sources.find((s) => s.sourceId === activeSourceId) ?? hub.sources[0]
    );
  }, [hub, activeSourceId]);

  const completedSet = useMemo(
    () => new Set<string>(libraryEntry?.completedUnits ?? []),
    [libraryEntry?.completedUnits],
  );

  const filteredChapters = useMemo(() => {
    const list = activeSource?.chapters ?? [];
    const q = chapterSearch.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (c) =>
        c.title.toLowerCase().includes(q) || c.unitKey.toLowerCase().includes(q),
    );
  }, [activeSource, chapterSearch]);

  // Next unread chapter — MUST be declared BEFORE any conditional `return null` (React Rules of Hooks!)
  const nextChapterIndex = useMemo(() => {
    const list = activeSource?.chapters ?? [];
    if (list.length === 0) return -1;
    // Chapters are typically newest-first; scan from oldest (end) to find first unread!
    for (let i = list.length - 1; i >= 0; i--) {
      if (!completedSet.has(list[i].unitKey)) return i;
    }
    return 0;
  }, [activeSource, completedSet]);

  if (!media) return null;

  const entryKey =
    libraryEntry?.entryKey ?? `manga:${normalizeMangaLookup(media.title)}`;
  const totalChaptersDetected =
    activeSource?.chapterCount ||
    media.totalChapters ||
    libraryEntry?.totalUnits ||
    undefined;

  const entryInput: UpsertEntryInput = {
    entryKey,
    mediaKind: "manga",
    title: media.title,
    titleAlt: media.titleNative ?? media.titleEnglish ?? null,
    aliases: hub?.synonyms ?? libraryEntry?.aliases ?? [],
    coverUrl: media.coverUrl,
    score: media.score,
    genres: media.genres,
    author: media.author,
    anilistId: media.anilistId,
    malId: media.malId,
    sourceName: activeSource?.sourceName ?? media.sourceHint ?? null,
    sourceUrl: activeSource?.mangaUrl ?? media.sourceUrl ?? null,
    totalUnits: totalChaptersDetected ?? null,
  };

  const readCount = libraryEntry?.completedUnits.length ?? 0;
  const remainingCount = totalChaptersDetected
    ? Math.max(totalChaptersDetected - readCount, 0)
    : null;

  const handleToggleChapterRead = async (ch: MangaChapterItem) => {
    const nextRead = !completedSet.has(ch.unitKey);
    try {
      const updated = await api.libraryToggleUnit({
        input: entryInput,
        unitId: ch.unitKey,
        unitNumber: ch.chapterNumber,
        unitLabel: ch.title,
        completed: nextRead,
      });
      onLibraryEntryUpdated(updated);
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    }
  };

  const handleMarkUpToChapter = async (ch: MangaChapterItem) => {
    const list = activeSource?.chapters ?? [];
    const targetNum = ch.chapterNumber;
    const toMark: string[] = [];
    if (targetNum !== null) {
      for (const item of list) {
        if (item.chapterNumber !== null && item.chapterNumber <= targetNum) {
          toMark.push(item.unitKey);
        }
      }
    } else {
      const idx = list.findIndex((x) => x.id === ch.id);
      if (idx >= 0) {
        for (let i = idx; i < list.length; i++) toMark.push(list[i].unitKey);
      }
    }
    if (toMark.length === 0) toMark.push(ch.unitKey);
    try {
      const updated = await api.libraryMarkUnitsBatch({
        input: entryInput,
        unitIds: toMark,
        markCompleted: true,
        markStatusCompleted: toMark.length >= list.length,
      });
      onLibraryEntryUpdated(updated);
      onToast(
        pt ? "Progresso salvo" : "Progress saved",
        pt
          ? `${toMark.length} capítulo(s) marcados até ${ch.title}`
          : `${toMark.length} chapter(s) marked up to ${ch.title}`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    }
  };

  const handleMarkAllRead = async () => {
    const list = activeSource?.chapters ?? [];
    const ids =
      list.length > 0
        ? list.map((c) => c.unitKey)
        : Array.from(
            { length: Math.min(media.totalChapters ?? 1, 5000) },
            (_, i) => String(i + 1),
          );
    const updated = await api.libraryMarkUnitsBatch({
      input: entryInput,
      unitIds: ids,
      markCompleted: true,
      markStatusCompleted: true,
    });
    onLibraryEntryUpdated(updated);
    onToast(
      pt ? "Obra marcada como lida!" : "Marked all chapters read!",
      `${ids.length} ${pt ? "capítulos salvos" : "chapters saved"}`,
      "success",
    );
  };

  const handleDownloadCbz = async (ch: MangaChapterItem) => {
    setDownloadingCbzId(ch.id);
    try {
      const job = await api.mangaCbzStartBatch({
        mangaTitle: media.title,
        coverUrl: media.coverUrl,
        chapters: [
          {
            title: ch.title,
            chapterNumber: ch.chapterNumber,
            unitKey: ch.unitKey,
            sourceId: ch.sourceId,
            url: ch.url,
          },
        ],
      });
      onToast(
        pt ? "Download CBZ iniciado (veja em Downloads)!" : "CBZ download started (check Downloads)!",
        `${ch.title} → ${job.targetFolder}`,
        "success",
      );
    } catch (err) {
      onToast(
        pt ? "Erro ao baixar CBZ" : "CBZ download failed",
        String(err),
        "error",
      );
    } finally {
      setDownloadingCbzId(null);
    }
  };

  const handleDownloadBatchCbz = async (chaptersToQueue: MangaChapterItem[]) => {
    if (chaptersToQueue.length === 0) {
      onToast(
        pt ? "Nenhum capítulo no intervalo" : "No chapters in range",
        pt
          ? "Verifique os números inicial e final informados."
          : "Check the start and end chapter numbers.",
        "error",
      );
      return;
    }
    setBatchStarting(true);
    try {
      const job = await api.mangaCbzStartBatch({
        mangaTitle: media.title,
        coverUrl: media.coverUrl,
        chapters: chaptersToQueue.map((c) => ({
          title: c.title,
          chapterNumber: c.chapterNumber,
          unitKey: c.unitKey,
          sourceId: c.sourceId,
          url: c.url,
        })),
      });
      onToast(
        pt
          ? `Baixando ${chaptersToQueue.length} capítulos em CBZ!`
          : `Downloading ${chaptersToQueue.length} CBZ chapters!`,
        pt
          ? `Acompanhe em tempo real na aba Downloads · Pasta: ${job.targetFolder}`
          : `Track live progress in Downloads tab · Folder: ${job.targetFolder}`,
        "success",
      );
    } catch (err) {
      onToast(
        pt ? "Erro ao iniciar download em lote" : "Batch CBZ download failed",
        String(err),
        "error",
      );
    } finally {
      setBatchStarting(false);
    }
  };

  const handleDownloadRangeCbz = () => {
    const list = activeSource?.chapters ?? [];
    const fromN = Number.parseFloat(rangeFrom.replace(",", "."));
    const toN = Number.parseFloat(rangeTo.replace(",", "."));
    if (Number.isNaN(fromN) || Number.isNaN(toN)) {
      onToast(
        pt ? "Informe o intervalo de capítulos" : "Enter chapter range",
        pt
          ? "Ex: do capítulo 1 até 50."
          : "Example: chapter 1 to 50.",
        "error",
      );
      return;
    }
    const lo = Math.min(fromN, toN);
    const hi = Math.max(fromN, toN);
    const selected = list.filter(
      (c) => c.chapterNumber !== null && c.chapterNumber >= lo && c.chapterNumber <= hi,
    );
    void handleDownloadBatchCbz(selected);
  };

  const synopsis =
    lang === "en"
      ? hub?.synopsisEn || media.synopsis || ""
      : hub?.synopsisPt || hub?.synopsisEn || media.synopsis || "";

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          className="fixed inset-0 z-50 flex items-center justify-center bg-[#04060E]/82 p-3 backdrop-blur-md sm:p-6"
          onClick={onClose}
        >
          <motion.div
            data-dark-surface="true"
            initial={{ opacity: 0, scale: 0.97, y: 12 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: 12 }}
            transition={{ duration: 0.2 }}
            onClick={(e) => e.stopPropagation()}
            className="relative flex max-h-[92vh] w-full max-w-5xl flex-col overflow-hidden rounded-2xl border border-white/15 bg-[#090D18] shadow-2xl"
          >
            {/* Top Banner Header */}
            <div className="relative h-48 shrink-0 overflow-hidden bg-[#0D1325] sm:h-56">
              {(media.bannerUrl || proxiedCover || media.coverUrl) && !bannerFailed && (
                <img
                  src={toCachedCoverUrl(
                    media.bannerUrl || proxiedCover || media.coverUrl,
                    { title: media.title, kind: "manga", key: entryKey },
                  )}
                  alt=""
                  referrerPolicy="no-referrer"
                  onError={() => setBannerFailed(true)}
                  className="h-full w-full object-cover opacity-55"
                />
              )}
              <div className="absolute inset-0 bg-gradient-to-t from-[#090D18] via-[#090D18]/65 to-transparent" />

              <div className="absolute top-3.5 right-3.5 flex items-center gap-2">
                <button
                  type="button"
                  onClick={onRefresh}
                  disabled={loading}
                  title={t.syncAgain}
                  className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border border-white/15 bg-black/65 text-white hover:border-[#10B981]"
                >
                  <RefreshCw
                    className={`h-4 w-4 ${loading ? "animate-spin" : ""}`}
                  />
                </button>
                <button
                  type="button"
                  onClick={onClose}
                  title={t.close}
                  className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border border-white/15 bg-black/65 text-white hover:border-red-400"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            {/* Scrollable Content */}
            <div className="-mt-24 flex-1 space-y-5 overflow-y-auto px-5 pb-7 sm:px-7">
              <div className="relative z-10 flex flex-col gap-5 sm:flex-row">
                <div className="anime-poster-frame h-56 w-40 shrink-0 overflow-hidden bg-[#101526] ring-2 ring-[#10B981]/50 shadow-2xl">
                  {(proxiedCover || media.coverUrl) && !coverFailed ? (
                    <LivingCover
                      src={proxiedCover || media.coverUrl}
                      alt={media.title}
                      enabled={livingCovers}
                      genres={media.genres}
                      seedKey={entryKey}
                      mediaKind="manga"
                      loading="eager"
                      onError={() => {
                        if (!proxiedCover && media.coverUrl) {
                          void api
                            .getMangaPageDataUrl(media.coverUrl, "https://www.mgeko.cc/")
                            .then((u) => setProxiedCover(u))
                            .catch(() => setCoverFailed(true));
                        } else {
                          setCoverFailed(true);
                        }
                      }}
                    />
                  ) : (
                    <div className="flex h-full w-full flex-col items-center justify-center gap-2 p-3 text-center text-[#858EA8]">
                      <BookOpen className="h-8 w-8 opacity-60" />
                      <span className="line-clamp-3 text-xs font-medium text-[#C5CBE0]">
                        {media.title}
                      </span>
                    </div>
                  )}
                </div>

                <div className="flex-1 pt-2 sm:pt-14">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="rounded-md bg-[#10B981] px-2 py-0.5 font-display text-xs font-bold text-[#06120E]">
                      {pt ? media.kindLabelPt : media.kindLabelEn}
                    </span>
                    {media.score && (
                      <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-white/[0.06] px-2 py-0.5 font-mono text-xs font-bold text-[#FBBF24]">
                        <Star className="h-3 w-3 fill-[#FBBF24]" />
                        {media.score}
                      </span>
                    )}
                    <span className="rounded-md border border-white/15 bg-white/[0.06] px-2 py-0.5 text-xs font-medium text-[#D5DCF0]">
                      {pt ? media.statusPt : media.statusEn}
                    </span>
                    {remainingCount !== null && (
                      <span className="rounded-md border border-[#FBBF24]/35 bg-[#FBBF24]/12 px-2 py-0.5 font-mono text-xs font-bold text-[#FDE68A]">
                        {t.remainingCount(
                          remainingCount,
                          pt ? "caps" : "chs",
                        )}
                      </span>
                    )}
                  </div>

                  <h2 className="mt-2 font-display text-2xl font-extrabold text-white sm:text-3xl">
                    {media.title}
                  </h2>
                  {(media.author || media.titleNative) && (
                    <p className="mt-0.5 text-xs text-[#9DA6C2]">
                      {[media.author, media.titleNative]
                        .filter(Boolean)
                        .join(" · ")}
                    </p>
                  )}

                  {media.genres.length > 0 && (
                    <div className="mt-2.5 flex flex-wrap gap-1.5">
                      {media.genres.slice(0, 8).map((g) => (
                        <span
                          key={g}
                          className="rounded-md border border-white/10 bg-white/[0.05] px-2 py-0.5 text-[11px] text-[#C5CBE0]"
                        >
                          {g}
                        </span>
                      ))}
                    </div>
                  )}

                  {synopsis && (
                    <p className="mt-3 text-sm leading-relaxed text-[#D5DCF0]">
                      {synopsis}
                    </p>
                  )}

                  {/* Primary Read CTA + Instant Offline CBZ CTA */}
                  {((activeSource && activeSource.chapters.length > 0) ||
                    offlineReaderChapters.length > 0) && (
                    <div className="mt-4 flex flex-wrap items-center gap-2.5">
                      {activeSource && activeSource.chapters.length > 0 && (
                        <button
                          type="button"
                          onClick={() =>
                            onOpenReader(
                              media,
                              activeSource.chapters,
                              nextChapterIndex >= 0 ? nextChapterIndex : 0,
                              entryInput,
                            )
                          }
                          className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl bg-gradient-to-r from-[#10B981] to-[#34D399] px-5 font-display text-sm font-bold text-[#06120E] hover:brightness-105"
                        >
                          <BookOpen className="h-4 w-4" />
                          <span>
                            {readCount > 0 && nextChapterIndex >= 0
                              ? `${t.mangaContinueRead} (${activeSource.chapters[nextChapterIndex].title})`
                              : t.mangaReadNow}
                          </span>
                        </button>
                      )}

                      {offlineReaderChapters.length > 0 && (
                        <button
                          type="button"
                          onClick={() =>
                            onOpenReader(
                              media,
                              offlineReaderChapters,
                              offlineReaderChapters.length - 1,
                              entryInput,
                            )
                          }
                          className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl border border-[#10B981]/50 bg-[#10B981]/18 px-4 font-display text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/30"
                        >
                          <HardDrive className="h-4 w-4" />
                          <span>
                            {pt
                              ? `Ler Offline (${offlineReaderChapters.length} CBZ)`
                              : `Read Offline (${offlineReaderChapters.length} CBZ)`}
                          </span>
                        </button>
                      )}

                      {activeSource && (
                        <button
                          type="button"
                          onClick={() => onOpenExternal(activeSource.mangaUrl)}
                          className="inline-flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-white/15 bg-white/[0.06] px-3.5 text-xs font-semibold text-[#E2E6F3] hover:bg-white/[0.12]"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>{activeSource.sourceName}</span>
                        </button>
                      )}
                    </div>
                  )}
                </div>
              </div>

              {/* Unified Favorites / Lists / Rating / Mark All / Auto-Save / Remove Bar */}
              <MediaLibraryControls
                lang={lang}
                entryInput={entryInput}
                entry={libraryEntry}
                customLists={customLists}
                autoSave={autoSave}
                onToggleAutoSave={onToggleAutoSave}
                onEntryUpdated={onLibraryEntryUpdated}
                onEntryRemoved={onLibraryEntryRemoved}
                onCreateList={onCreateList}
                onMarkAllCompleted={handleMarkAllRead}
                markAllLabel={t.markAllRead}
                unitLabelPlural={pt ? "caps" : "chs"}
                accent="emerald"
              />

              {/* Clear Read vs Remaining Chapters Summary */}
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/10 bg-[#0C1222] px-4 py-2.5 text-xs">
                <div className="flex flex-wrap items-center gap-2.5">
                  <span className="font-bold text-[#6EE7B7]">
                    {pt ? `Capítulos lidos: ${readCount}` : `Chapters read: ${readCount}`}
                    {totalChaptersDetected ? ` / ${totalChaptersDetected}` : ""}
                  </span>
                  {remainingCount !== null ? (
                    <span
                      className={`rounded-md px-2 py-0.5 font-mono font-bold ${
                        remainingCount === 0
                          ? "bg-[#10B981]/20 text-[#6EE7B7]"
                          : "bg-[#F59E0B]/20 text-[#FDE68A]"
                      }`}
                    >
                      {remainingCount === 0
                        ? pt
                          ? "Você está em dia!"
                          : "All caught up!"
                        : pt
                          ? `Faltam ${remainingCount} capítulos`
                          : `${remainingCount} chapters remaining`}
                    </span>
                  ) : (
                    <span className="text-[#9DA6C2]">
                      {pt
                        ? "Aguardando total de capítulos da fonte..."
                        : "Waiting for chapter count from source..."}
                    </span>
                  )}
                </div>
                {libraryEntry?.lastUnitLabel && (
                  <span className="text-[#9DA6C2]">
                    {pt ? "Último lido:" : "Last read:"}{" "}
                    <strong className="text-white">{libraryEntry.lastUnitLabel}</strong>
                  </span>
                )}
              </div>

              {/* Multi-Source English Reader Chapters */}
              <div className="rounded-2xl border border-white/12 bg-[#0D1325]/85 p-4 sm:p-5">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <h3 className="font-display text-base font-bold text-white">
                      {pt
                        ? "Capítulos para Leitura e Download CBZ"
                        : "Chapters for Reading & CBZ Download"}
                    </h3>
                    <p className="text-[11.5px] text-[#9DA6C2]">
                      {t.mangaSourcesPriority}
                    </p>
                  </div>

                  <div className="relative w-full sm:w-64">
                    <Search className="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-[#858EA8]" />
                    <input
                      type="text"
                      value={chapterSearch}
                      onChange={(e) => setChapterSearch(e.target.value)}
                      placeholder={
                        pt
                          ? "Filtrar capítulo (ex: 50, 120)..."
                          : "Filter chapter (e.g., 50, 120)..."
                      }
                      className="h-9 w-full rounded-lg border border-white/15 bg-[#070B16] pr-3 pl-8 text-xs text-white placeholder-[#7C85A0]"
                    />
                  </div>
                </div>

                {/* Source Tabs */}
                {hub && hub.sources.length > 0 && (
                  <div className="mt-3 flex flex-wrap gap-2">
                    {hub.sources.map((src) => {
                      const active = activeSource?.sourceId === src.sourceId;
                      return (
                        <button
                          key={src.sourceId}
                          type="button"
                          onClick={() => setActiveSourceId(src.sourceId)}
                          className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-xs font-bold transition-colors ${
                            active
                              ? "bg-[#10B981] text-[#06120E]"
                              : "border border-white/12 bg-[#080C18] text-[#C5CBE0] hover:text-white"
                          }`}
                        >
                          <span>
                            #{src.priority} {src.sourceName}
                          </span>
                          <span className="rounded bg-black/20 px-1.5 py-0.5 font-mono text-[10.5px]">
                            {src.chapterCount}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}

                {/* Ultra-Fast Batch CBZ Downloader: Full Manga OR Custom Range (X to Y) */}
                {activeSource && activeSource.chapters.length > 0 && (
                  <div className="mt-3.5 flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-[#10B981]/25 bg-[#081214]/90 p-3">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        disabled={batchStarting}
                        onClick={() =>
                          void handleDownloadBatchCbz(activeSource.chapters)
                        }
                        className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-[#10B981] px-3.5 text-xs font-extrabold text-[#06120E] hover:brightness-110 disabled:opacity-50"
                      >
                        {batchStarting ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <FolderDown className="h-3.5 w-3.5" />
                        )}
                        <span>
                          {pt
                            ? `Baixar Mangá Inteiro (${activeSource.chapters.length} caps)`
                            : `Download Full Manga (${activeSource.chapters.length} chs)`}
                        </span>
                      </button>

                      {offlineChapters.length > 0 && (
                        <span className="inline-flex items-center gap-1 rounded-md border border-[#10B981]/35 bg-[#10B981]/15 px-2 py-1 font-mono text-[11px] font-bold text-[#6EE7B7]">
                          <HardDrive className="h-3 w-3" />
                          {offlineChapters.length}{" "}
                          {pt ? "já baixados no disco" : "already offline"}
                        </span>
                      )}
                    </div>

                    <div className="flex flex-wrap items-center gap-1.5 text-xs">
                      <span className="text-[11px] font-semibold text-[#9DA6C2]">
                        {pt ? "Baixar do Cap." : "Range Ch."}
                      </span>
                      <input
                        type="number"
                        step="any"
                        min="0"
                        value={rangeFrom}
                        onChange={(e) => setRangeFrom(e.target.value)}
                        placeholder="1"
                        className="h-8 w-16 rounded-lg border border-white/15 bg-[#070B16] px-2 text-center font-mono text-xs text-white"
                      />
                      <span className="text-[11px] text-[#9DA6C2]">
                        {pt ? "até" : "to"}
                      </span>
                      <input
                        type="number"
                        step="any"
                        min="0"
                        value={rangeTo}
                        onChange={(e) => setRangeTo(e.target.value)}
                        placeholder={String(activeSource.chapters.length)}
                        className="h-8 w-16 rounded-lg border border-white/15 bg-[#070B16] px-2 text-center font-mono text-xs text-white"
                      />
                      <button
                        type="button"
                        disabled={batchStarting}
                        onClick={handleDownloadRangeCbz}
                        className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-[#F59E0B]/45 bg-[#F59E0B]/15 px-3 text-xs font-bold text-[#FDE68A] hover:bg-[#F59E0B]/25 disabled:opacity-50"
                      >
                        <Download className="h-3.5 w-3.5" />
                        <span>{pt ? "Baixar Intervalo" : "Download Range"}</span>
                      </button>
                    </div>
                  </div>
                )}

                {loading && !activeSource && (
                  <div className="flex items-center justify-center gap-2.5 py-10 text-sm text-[#9DA6C2]">
                    <Loader2 className="h-5 w-5 animate-spin text-[#10B981]" />
                    <span>
                      {pt
                        ? "Consultando MangaGeko, MangaVyvy, ManhuaPlus e ManhuaUS..."
                        : "Querying MangaGeko, MangaVyvy, ManhuaPlus, and ManhuaUS..."}
                    </span>
                  </div>
                )}

                {error && (
                  <div className="mt-3 rounded-lg border border-red-500/35 bg-red-500/10 p-3 text-xs text-red-200">
                    {error}
                  </div>
                )}

                {!loading && (!activeSource || filteredChapters.length === 0) && (
                  <div className="py-8 text-center text-sm text-[#9DA6C2]">
                    {pt
                      ? "Nenhum capítulo localizado nas 4 fontes para este filtro. Tente clicar em Atualizar ou buscar pelo título em inglês."
                      : "No chapters matched across the 4 sources. Try refreshing or searching by English title."}
                  </div>
                )}

                {filteredChapters.length > 0 && activeSource && (
                  <div className="mt-4 max-h-[380px] space-y-1.5 overflow-y-auto pr-1">
                    {filteredChapters.slice(0, 300).map((ch) => {
                      const isRead = completedSet.has(ch.unitKey);
                      const offlineHit = offlineByUnitKey.get(ch.unitKey);
                      const realIdx = activeSource.chapters.findIndex(
                        (x) => x.id === ch.id,
                      );
                      const busyCbz = downloadingCbzId === ch.id;
                      return (
                        <div
                          key={ch.id}
                          className={`flex flex-wrap items-center justify-between gap-2 rounded-xl border px-3 py-2 transition-colors ${
                            isRead
                              ? "border-[#10B981]/25 bg-[#10B981]/[0.07]"
                              : "border-white/10 bg-[#080C18]/90 hover:border-white/25"
                          }`}
                        >
                          <div className="flex min-w-0 flex-1 items-center gap-2.5">
                            <button
                              type="button"
                              onClick={() => void handleToggleChapterRead(ch)}
                              title={
                                isRead
                                  ? pt
                                    ? "Desmarcar lido"
                                    : "Mark unread"
                                  : pt
                                    ? "Marcar como lido"
                                    : "Mark as read"
                              }
                              className={`flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md border transition-colors ${
                                isRead
                                  ? "border-[#10B981] bg-[#10B981] text-[#06120E]"
                                  : "border-white/25 bg-transparent text-transparent hover:border-[#10B981]"
                              }`}
                            >
                              <Check className="h-3.5 w-3.5" strokeWidth={3} />
                            </button>

                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span
                                  className={`truncate text-xs font-semibold sm:text-sm ${
                                    isRead ? "text-[#9DA6C2]" : "text-white"
                                  }`}
                                >
                                  {ch.title}
                                </span>
                                {offlineHit && (
                                  <span className="shrink-0 rounded bg-[#10B981]/20 px-1.5 py-0.5 font-mono text-[10px] font-bold text-[#6EE7B7]">
                                    Offline CBZ
                                  </span>
                                )}
                              </div>
                              {ch.dateLabel && (
                                <div className="text-[11px] text-[#7C85A0]">
                                  {ch.dateLabel}
                                </div>
                              )}
                            </div>
                          </div>

                          <div className="flex items-center gap-1.5">
                            <button
                              type="button"
                              onClick={() => void handleMarkUpToChapter(ch)}
                              title={t.markUpToHere}
                              className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-white/12 bg-white/[0.04] px-2 text-[11px] font-medium text-[#C5CBE0] hover:border-[#38BDF8]/50 hover:text-white"
                            >
                              <CheckCheck className="h-3.5 w-3.5 text-[#38BDF8]" />
                              <span className="hidden sm:inline">
                                {t.markUpToHere}
                              </span>
                            </button>

                            {!offlineHit && (
                              <button
                                type="button"
                                disabled={busyCbz}
                                onClick={() => void handleDownloadCbz(ch)}
                                title={t.mangaDownloadCbz}
                                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-white/12 bg-white/[0.04] px-2.5 text-[11px] font-semibold text-[#E2E6F3] hover:border-[#F59E0B]/60 hover:text-[#FBBF24] disabled:opacity-50"
                              >
                                {busyCbz ? (
                                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                                ) : (
                                  <Download className="h-3.5 w-3.5" />
                                )}
                                <span>CBZ</span>
                              </button>
                            )}

                            <button
                              type="button"
                              onClick={() => {
                                if (offlineHit) {
                                  const offIdx = offlineReaderChapters.findIndex(
                                    (x) => x.unitKey === offlineHit.unitKey,
                                  );
                                  onOpenReader(
                                    media,
                                    offlineReaderChapters,
                                    offIdx >= 0 ? offIdx : 0,
                                    entryInput,
                                  );
                                } else {
                                  onOpenReader(
                                    media,
                                    activeSource.chapters,
                                    realIdx >= 0 ? realIdx : 0,
                                    entryInput,
                                  );
                                }
                              }}
                              className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg bg-[#10B981] px-3 text-xs font-bold text-[#06120E] hover:brightness-110"
                            >
                              <BookOpen className="h-3.5 w-3.5" />
                              <span>
                                {offlineHit
                                  ? pt
                                    ? "Ler Offline"
                                    : "Read Offline"
                                  : pt
                                    ? "Ler"
                                    : "Read"}
                              </span>
                            </button>
                          </div>
                        </div>
                      );
                    })}
                    {filteredChapters.length > 300 && (
                      <p className="py-2 text-center text-xs text-[#858EA8]">
                        {pt
                          ? `Mostrando os primeiros 300 de ${filteredChapters.length} capítulos. Use o filtro acima para localizar um capítulo específico.`
                          : `Showing first 300 of ${filteredChapters.length} chapters. Use the search filter above to jump directly.`}
                      </p>
                    )}
                  </div>
                )}
              </div>

              {/* Recommendations */}
              {hub && hub.recommendations.length > 0 && (
                <div>
                  <h3 className="mb-3 font-display text-sm font-bold text-[#E2E6F3]">
                    {pt ? "Obras Semelhantes" : "Similar Titles"}
                  </h3>
                  <div className="grid grid-cols-3 gap-3 sm:grid-cols-6">
                    {hub.recommendations.slice(0, 6).map((rec) => (
                      <button
                        key={rec.id}
                        type="button"
                        onClick={() => onSelectManga(rec)}
                        className="group cursor-pointer text-left"
                      >
                        <div className="aspect-[2/3] overflow-hidden rounded-lg bg-[#101526] ring-1 ring-white/12 group-hover:ring-[#10B981]">
                          <img
                            src={toCachedCoverUrl(rec.coverUrl, {
                              title: rec.title,
                              kind: "manga",
                            })}
                            alt={rec.title}
                            loading="lazy"
                            referrerPolicy="no-referrer"
                            className="h-full w-full object-cover"
                          />
                        </div>
                        <div className="mt-1 line-clamp-2 text-[11px] font-medium text-[#D5DCF0] group-hover:text-[#6EE7B7]">
                          {rec.title}
                        </div>
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
