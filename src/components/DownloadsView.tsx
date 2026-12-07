import { useEffect, useState } from "react";
import {
  BookOpen,
  CalendarClock,
  CheckCircle2,
  Film,
  FolderCheck,
  FolderDown,
  FolderOpen,
  HardDriveDownload,
  Loader2,
  Magnet,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Square,
  Trash2,
  Tv,
  Users,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { formatBytes, formatSpeed, toCachedCoverUrl } from "../lib/tauri";
import type {
  CbzDownloadJob,
  LocalLibraryFolderItem,
  MediaDownloadDirs,
  OfflineMangaFolder,
  P2pDownloadItem,
  P2pSessionSnapshot,
  SeriesFolderStatus,
} from "../types/anime";

function FolderCoverThumb({
  src,
  alt,
  fallback,
}: {
  src: string | null;
  alt: string;
  fallback: "folder" | "tv" | "manga";
}) {
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    setFailed(false);
  }, [src]);

  const effectiveSrc = toCachedCoverUrl(src, {
    title: alt,
    kind: fallback === "manga" ? "manga" : fallback === "tv" ? "series" : "anime",
  });

  if (!effectiveSrc || failed) {
    return (
      <div
        className={`flex h-20 w-14 shrink-0 items-center justify-center rounded-lg bg-white/[0.06] ${
          fallback === "tv"
            ? "text-[#F59E0B]"
            : fallback === "manga"
              ? "text-[#10B981]"
              : "text-[#9DA6C2]"
        }`}
      >
        {fallback === "tv" ? (
          <Tv className="h-5 w-5" />
        ) : fallback === "manga" ? (
          <BookOpen className="h-5 w-5" />
        ) : (
          <FolderOpen className="h-5 w-5" />
        )}
      </div>
    );
  }

  return (
    <img
      src={effectiveSrc}
      alt={alt}
      loading="eager"
      decoding="async"
      referrerPolicy="no-referrer"
      onError={() => setFailed(true)}
      className="h-20 w-14 shrink-0 rounded-lg bg-white/[0.04] object-cover"
    />
  );
}

interface DownloadsViewProps {
  lang: AppLanguage;
  snapshot: P2pSessionSnapshot | null;
  mediaDirs: MediaDownloadDirs;
  libraryFolders: LocalLibraryFolderItem[];
  trackedSeries: SeriesFolderStatus[];
  cbzJobs: CbzDownloadJob[];
  offlineMangas: OfflineMangaFolder[];
  scanningLibrary: boolean;
  onScanAndSyncAll: () => void;
  onCompleteFolderMissing: (item: LocalLibraryFolderItem) => void;
  onToggleFolderAutoSync: (item: LocalLibraryFolderItem, enabled: boolean) => void;
  onCompleteSeriesMissing: (series: SeriesFolderStatus) => void;
  onToggleSeriesAutoSync: (series: SeriesFolderStatus, enabled: boolean) => void;
  onChooseDefaultFolder: () => void;
  onChooseCinemaFolder: () => void;
  onChooseMangaFolder: () => void;
  onCancelCbzJob: (jobId: string) => void;
  onClearFinishedCbzJobs: () => void;
  onOpenOfflineManga: (folder: OfflineMangaFolder) => void;
  onOpenLocalCbzFile: () => void;
  onAddManualMagnet: (magnet: string, title: string) => Promise<void>;
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onRemove: (id: number, deleteFiles: boolean) => void;
  onOpenFolder: (path: string) => void;
}

export function DownloadsView({
  lang,
  snapshot,
  mediaDirs,
  libraryFolders,
  trackedSeries,
  cbzJobs,
  offlineMangas,
  scanningLibrary,
  onScanAndSyncAll,
  onCompleteFolderMissing,
  onToggleFolderAutoSync,
  onCompleteSeriesMissing,
  onToggleSeriesAutoSync,
  onChooseDefaultFolder,
  onChooseCinemaFolder,
  onChooseMangaFolder,
  onCancelCbzJob,
  onClearFinishedCbzJobs,
  onOpenOfflineManga,
  onOpenLocalCbzFile,
  onAddManualMagnet,
  onPause,
  onResume,
  onRemove,
  onOpenFolder,
}: DownloadsViewProps) {
  const t = uiCopy(lang);
  const [magnetInput, setMagnetInput] = useState("");
  const [titleInput, setTitleInput] = useState("");
  const [adding, setAdding] = useState(false);

  const items = snapshot?.items ?? [];

  const statusBadge = (
    item: P2pDownloadItem,
  ): { label: string; classes: string } => {
    switch (item.state) {
      case "completed":
        return {
          label: t.completedBadge,
          classes: "bg-[#10B981]/20 text-[#6EE7B7]",
        };
      case "queued":
        return {
          label: t.queuePositionBadge(item.queuePosition ?? 1),
          classes: "bg-[#38BDF8]/20 text-[#7DD3FC]",
        };
      case "paused":
        return {
          label: t.pausedBadge,
          classes: "bg-white/10 text-[#C5CBE0]",
        };
      case "error":
        return {
          label: t.errorBadge,
          classes: "bg-[#FF2E63]/25 text-[#FF9EB5]",
        };
      case "initializing":
        return {
          label: t.connectingPeersBadge,
          classes: "bg-[#FBBF24]/20 text-[#FDE68A]",
        };
      default:
        return {
          label: t.downloadingSingleBadge,
          classes: "bg-[#FF2E63] text-white",
        };
    }
  };

  const handleManualSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const m = magnetInput.trim();
    if (!m) return;
    setAdding(true);
    try {
      await onAddManualMagnet(m, titleInput.trim() || "Anime Download");
      setMagnetInput("");
      setTitleInput("");
    } finally {
      setAdding(false);
    }
  };

  return (
    <div className="space-y-6">
      {/* Header & Folder Controls */}
      <div className="yozora-stage flex flex-col justify-between gap-4 rounded-2xl p-6 lg:flex-row lg:items-center">
        <div>
          <div className="font-jp text-xs font-bold text-[#FF6B8B]">
            順次ダウンロード &amp; フォルダ同期
          </div>
          <h1 className="font-display text-2xl font-extrabold text-white sm:text-3xl">
            {t.downloadsTitle}
          </h1>
          <p className="mt-1 text-sm text-[#C5CBE0]">
            {t.downloadsSub} ·{" "}
            <span className="font-mono text-xs text-white">
              {snapshot?.defaultDownloadDir || "Downloads\\Yozora Animes"}
            </span>
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          {snapshot && snapshot.activeCount > 0 && (
            <div className="rounded-xl border border-[#10B981]/35 bg-[#10B981]/12 px-3.5 py-2 font-mono text-xs font-semibold text-[#6EE7B7]">
              ↓ {formatSpeed(snapshot.totalDownloadBps)}
              {snapshot.queuedCount > 0
                ? ` · +${snapshot.queuedCount} ${lang === "pt-BR" ? "na fila" : "queued"}`
                : ""}
            </div>
          )}

          <button
            type="button"
            disabled={scanningLibrary}
            onClick={onScanAndSyncAll}
            className="anime-btn-crimson h-10 px-4 text-xs"
          >
            {scanningLibrary ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <RefreshCw className="h-4 w-4" />
            )}
            <span>{t.scanFoldersBtn}</span>
          </button>

          <button
            type="button"
            onClick={onChooseDefaultFolder}
            className="anime-btn-ivory h-10 px-4 text-xs"
          >
            <FolderOpen className="h-4 w-4" />
            <span>{lang === "pt-BR" ? "Pasta Animes" : "Anime Folder"}</span>
          </button>

          <button
            type="button"
            onClick={onChooseCinemaFolder}
            className="inline-flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-[#F59E0B]/40 bg-[#F59E0B]/15 px-3.5 text-xs font-bold text-[#FDE68A] hover:bg-[#F59E0B]/25"
          >
            <Film className="h-4 w-4" />
            <span>
              {lang === "pt-BR" ? "Pasta Filmes & Séries" : "Movies & TV Folder"}
            </span>
          </button>

          <button
            type="button"
            onClick={onChooseMangaFolder}
            className="inline-flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-[#10B981]/40 bg-[#10B981]/15 px-3.5 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/25"
          >
            <BookOpen className="h-4 w-4" />
            <span>
              {lang === "pt-BR" ? "Pasta Mangás (CBZ)" : "Manga CBZ Folder"}
            </span>
          </button>
        </div>
      </div>

      {/* Active Dedicated Folders Summary Strip */}
      <div className="grid grid-cols-1 gap-2.5 md:grid-cols-3">
        {[
          {
            label: lang === "pt-BR" ? "Pasta Animes" : "Anime Folder",
            path: mediaDirs.animeDir || snapshot?.defaultDownloadDir || "—",
            color: "border-[#FF2E63]/30 text-[#FF9EB5]",
            onPick: onChooseDefaultFolder,
          },
          {
            label: lang === "pt-BR" ? "Pasta Filmes & Séries" : "Movies & TV Folder",
            path: mediaDirs.cinemaDir || mediaDirs.animeDir || "—",
            color: "border-[#F59E0B]/30 text-[#FDE68A]",
            onPick: onChooseCinemaFolder,
          },
          {
            label: lang === "pt-BR" ? "Pasta Mangás (CBZ Offline)" : "Manga Folder (Offline CBZ)",
            path: mediaDirs.mangaDir || "—",
            color: "border-[#10B981]/30 text-[#6EE7B7]",
            onPick: onChooseMangaFolder,
          },
        ].map((box) => (
          <div
            key={box.label}
            className={`yozora-panel flex items-center justify-between gap-2 rounded-xl border px-3.5 py-2.5 ${box.color}`}
          >
            <div className="min-w-0">
              <div className="text-[11px] font-bold">{box.label}</div>
              <div className="truncate font-mono text-[10.5px] text-[#C5CBE0]">
                {box.path}
              </div>
            </div>
            <button
              type="button"
              onClick={box.onPick}
              className="shrink-0 cursor-pointer rounded-lg border border-white/15 bg-white/[0.06] px-2.5 py-1 text-[11px] font-semibold text-white hover:border-white/40"
            >
              {lang === "pt-BR" ? "Alterar" : "Change"}
            </button>
          </div>
        ))}
      </div>

      {/* Live Manga CBZ Batch Downloads Queue */}
      {cbzJobs.length > 0 && (
        <section className="yozora-stage space-y-3 rounded-2xl border border-[#10B981]/25 p-5 sm:p-6">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.1] pb-3">
            <div className="flex items-center gap-2">
              <BookOpen className="h-4 w-4 text-[#10B981]" />
              <h2 className="font-display text-base font-bold text-white sm:text-lg">
                {lang === "pt-BR"
                  ? "Downloads de Mangás (CBZ em Lote)"
                  : "Manga CBZ Batch Downloads"}
              </h2>
            </div>
            <button
              type="button"
              onClick={onClearFinishedCbzJobs}
              className="cursor-pointer rounded-lg border border-white/12 bg-white/[0.05] px-2.5 py-1 text-xs font-semibold text-[#C5CBE0] hover:text-white"
            >
              {lang === "pt-BR" ? "Limpar concluídos" : "Clear finished"}
            </button>
          </div>

          <div className="space-y-2.5">
            {cbzJobs.map((job) => {
              const pct =
                job.totalChapters > 0
                  ? Math.min(100, (job.completedChapters / job.totalChapters) * 100)
                  : 0;
              return (
                <div
                  key={job.jobId}
                  className="yozora-panel flex flex-col gap-3 rounded-xl p-3.5 sm:flex-row sm:items-center"
                >
                  <FolderCoverThumb
                    src={job.coverUrl}
                    alt={job.mangaTitle}
                    fallback="manga"
                  />
                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={`rounded px-2 py-0.5 text-[11px] font-bold ${
                          job.state === "completed"
                            ? "bg-[#10B981]/20 text-[#6EE7B7]"
                            : job.state === "cancelled"
                              ? "bg-white/10 text-[#C5CBE0]"
                              : job.state === "error"
                                ? "bg-red-500/20 text-red-300"
                                : "bg-[#10B981] text-[#06120E]"
                        }`}
                      >
                        {job.state === "downloading"
                          ? lang === "pt-BR"
                            ? "Baixando CBZ..."
                            : "Downloading CBZ..."
                          : job.state === "completed"
                            ? lang === "pt-BR"
                              ? "Concluído"
                              : "Completed"
                            : job.state === "cancelled"
                              ? lang === "pt-BR"
                                ? "Cancelado"
                                : "Cancelled"
                              : "Erro"}
                      </span>
                      <span className="font-display text-sm font-bold text-white">
                        {job.mangaTitle}
                      </span>
                      <span className="font-mono text-xs text-[#6EE7B7]">
                        {job.completedChapters} / {job.totalChapters}{" "}
                        {lang === "pt-BR" ? "caps" : "chs"}
                      </span>
                      {job.downloadedBytes > 0 && (
                        <span className="font-mono text-[11px] text-[#9DA6C2]">
                          · {formatBytes(job.downloadedBytes)}
                        </span>
                      )}
                    </div>

                    {job.currentChapterTitle && (
                      <div className="truncate font-mono text-[11px] text-[#9DA6C2]">
                        {lang === "pt-BR" ? "Baixando:" : "Downloading:"}{" "}
                        {job.currentChapterTitle}
                      </div>
                    )}

                    <div className="h-2 w-full overflow-hidden rounded-full bg-white/10">
                      <div
                        className="h-full origin-left rounded-full bg-[#10B981] transition-transform duration-300"
                        style={{ transform: `scaleX(${pct / 100})` }}
                      />
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    {job.state === "downloading" && (
                      <button
                        type="button"
                        onClick={() => onCancelCbzJob(job.jobId)}
                        className="inline-flex h-9 cursor-pointer items-center gap-1 rounded-lg border border-red-400/40 bg-red-500/15 px-3 text-xs font-bold text-red-200 hover:bg-red-500 hover:text-white"
                      >
                        <Square className="h-3 w-3" />
                        <span>{lang === "pt-BR" ? "Parar" : "Stop"}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => onOpenFolder(job.targetFolder)}
                      className="anime-btn-ghost h-9 px-3 text-xs"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      <span>{t.openFolderBtn}</span>
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      {/* Offline Downloaded Mangas Scanner (Auto-Detected CBZ Folders!) */}
      <section className="yozora-stage space-y-4 rounded-2xl border border-[#10B981]/20 p-5 sm:p-6">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.1] pb-3">
          <div className="flex items-center gap-2">
            <BookOpen className="h-4 w-4 text-[#10B981]" />
            <h2 className="font-display text-base font-bold text-white sm:text-lg">
              {lang === "pt-BR"
                ? "Mangás Baixados no Disco (Leitura Offline CBZ)"
                : "Offline Downloaded Manga (Local CBZ Library)"}
            </h2>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onOpenLocalCbzFile}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[#10B981]/40 bg-[#10B981]/15 px-3 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/25"
            >
              <BookOpen className="h-3.5 w-3.5" />
              <span>
                {lang === "pt-BR" ? "Abrir arquivo .CBZ" : "Open .CBZ File"}
              </span>
            </button>
            <span className="font-mono text-xs text-[#9DA6C2]">
              {offlineMangas.length}{" "}
              {lang === "pt-BR" ? "mangá(s)" : "manga"}
            </span>
          </div>
        </div>

        {offlineMangas.length === 0 ? (
          <p className="text-sm text-[#9DA6C2]">
            {lang === "pt-BR"
              ? "Nenhum mangá CBZ detectado nesta pasta ainda. Baixe capítulos (ou um mangá inteiro) dentro dos detalhes de qualquer obra ou selecione sua pasta de mangás acima!"
              : "No offline CBZ manga detected in your Manga folder yet. Download chapters or a full manga from any title, or choose your Manga folder above!"}
          </p>
        ) : (
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
            {offlineMangas.map((mf) => (
              <div
                key={mf.folderPath}
                className="yozora-panel flex items-center gap-3.5 rounded-xl p-3"
              >
                <FolderCoverThumb
                  src={mf.coverUrl}
                  alt={mf.mangaTitle}
                  fallback="manga"
                />
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                    <span className="rounded bg-[#10B981]/20 px-1.5 py-0.5 font-mono font-bold text-[#6EE7B7]">
                      {mf.chapterCount} CBZ
                    </span>
                    <span className="font-mono text-[#9DA6C2]">
                      {formatBytes(mf.totalSizeBytes)}
                    </span>
                    <span className="rounded bg-white/10 px-1.5 py-0.5 text-[10px] font-semibold text-[#D5DCF0]">
                      Offline + OCR IA
                    </span>
                  </div>
                  <div className="truncate font-display text-sm font-bold text-white">
                    {mf.mangaTitle}
                  </div>
                  <div className="flex flex-wrap items-center gap-2 pt-1">
                    <button
                      type="button"
                      onClick={() => onOpenOfflineManga(mf)}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-[#10B981] px-3 text-xs font-bold text-[#06120E] hover:brightness-110"
                    >
                      <BookOpen className="h-3.5 w-3.5" />
                      <span>
                        {lang === "pt-BR" ? "Ler Offline" : "Read Offline"}
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => onOpenFolder(mf.folderPath)}
                      className="anime-btn-ghost h-8 px-2.5 text-[11.5px]"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Smart Local Anime Folders Scanner */}
      <section className="yozora-stage space-y-4 rounded-2xl p-5 sm:p-6">
        <div className="flex items-center justify-between border-b border-white/[0.1] pb-3">
          <h2 className="font-display text-base font-bold text-white sm:text-lg">
            {t.librarySectionTitle}
          </h2>
          <span className="font-mono text-xs text-[#9DA6C2]">
            {libraryFolders.length}{" "}
            {lang === "pt-BR" ? "pasta(s)" : "folder(s)"}
          </span>
        </div>

        {libraryFolders.length === 0 ? (
          <p className="text-sm text-[#9DA6C2]">{t.libraryEmptyHint}</p>
        ) : (
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
            {libraryFolders.map((folder) => {
              const missing = folder.missingEpisodes.length;
              const have = folder.downloadedEpisodes.length;
              return (
                <div
                  key={folder.folderPath}
                  className="yozora-panel flex items-center gap-3.5 rounded-xl p-3"
                >
                  <FolderCoverThumb
                    src={folder.coverUrl}
                    alt={folder.displayTitle}
                    fallback="folder"
                  />

                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span
                        className={`rounded px-1.5 py-0.5 font-semibold ${
                          folder.isReleasing
                            ? "bg-[#FF2E63] text-white"
                            : "bg-white/10 text-[#C5CBE0]"
                        }`}
                      >
                        {lang === "en" ? folder.statusEn : folder.statusPt}
                      </span>
                      <span className="font-mono text-[#6EE7B7]">
                        {have} EP {lang === "pt-BR" ? "na pasta" : "saved"}
                      </span>
                      {missing > 0 ? (
                        <span className="font-mono font-semibold text-[#FDE68A]">
                          ·{" "}
                          {lang === "pt-BR"
                            ? `Faltam ${missing} EP`
                            : `${missing} missing`}
                        </span>
                      ) : (
                        <span className="inline-flex items-center gap-1 font-semibold text-[#6EE7B7]">
                          <CheckCircle2 className="h-3 w-3" />
                          {t.upToDateBadge}
                        </span>
                      )}
                    </div>

                    <div className="truncate font-display text-sm font-bold text-white">
                      {folder.displayTitle}
                    </div>

                    <div className="flex flex-wrap items-center gap-2 pt-1">
                      {missing > 0 && (
                        <button
                          type="button"
                          onClick={() => onCompleteFolderMissing(folder)}
                          className="anime-btn-crimson h-8 px-3 text-[11.5px]"
                        >
                          <FolderDown className="h-3.5 w-3.5" />
                          <span>{t.completeMissingBtn(missing)}</span>
                        </button>
                      )}

                      <button
                        type="button"
                        onClick={() =>
                          onToggleFolderAutoSync(
                            folder,
                            !folder.autoSyncEnabled,
                          )
                        }
                        className={
                          folder.autoSyncEnabled
                            ? "anime-btn-ivory h-8 px-3 text-[11.5px]"
                            : "anime-btn-ghost h-8 px-3 text-[11.5px]"
                        }
                      >
                        <FolderCheck className="h-3.5 w-3.5" />
                        <span>
                          {folder.autoSyncEnabled
                            ? t.autoDownloadToggleOn
                            : t.autoDownloadToggleOff}
                        </span>
                      </button>

                      <button
                        type="button"
                        onClick={() => onOpenFolder(folder.folderPath)}
                        className="anime-btn-ghost h-8 px-2.5 text-[11.5px]"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Tracked TV Series Folders (Auto-Sync & Missing Episodes) */}
      <section className="yozora-stage space-y-4 rounded-2xl border border-[#F59E0B]/15 p-5 sm:p-6">
        <div className="flex items-center justify-between border-b border-white/[0.1] pb-3">
          <div className="flex items-center gap-2">
            <Tv className="h-4 w-4 text-[#F59E0B]" />
            <h2 className="font-display text-base font-bold text-white sm:text-lg">
              {t.seriesLibrarySectionTitle}
            </h2>
          </div>
          <span className="font-mono text-xs text-[#9DA6C2]">
            {trackedSeries.length}{" "}
            {lang === "pt-BR" ? "série(s)" : "series"}
          </span>
        </div>

        {trackedSeries.length === 0 ? (
          <p className="text-sm text-[#9DA6C2]">{t.seriesLibraryEmptyHint}</p>
        ) : (
          <div className="grid grid-cols-1 gap-3 lg:grid-cols-2">
            {trackedSeries.map((series) => {
              const missing = series.missingEpisodes.length;
              const have = series.downloadedEpisodes.length;
              const nextLabel =
                lang === "en"
                  ? series.nextEpisodeLabelEn
                  : series.nextEpisodeLabelPt;
              return (
                <div
                  key={`${series.imdbId}-${series.season}`}
                  className="yozora-panel flex items-center gap-3.5 rounded-xl p-3"
                >
                  <FolderCoverThumb
                    src={series.posterUrl}
                    alt={series.title}
                    fallback="tv"
                  />

                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span className="rounded bg-[#F59E0B]/22 px-1.5 py-0.5 font-display font-bold text-[#FDE68A]">
                        {t.cinemaSeasonTab(series.season)}
                      </span>
                      <span className="font-mono text-[#6EE7B7]">
                        {have} EP {lang === "pt-BR" ? "na pasta" : "saved"}
                      </span>
                      {missing > 0 ? (
                        <span className="font-mono font-semibold text-[#FDE68A]">
                          ·{" "}
                          {lang === "pt-BR"
                            ? `Faltam ${missing} EP`
                            : `${missing} missing`}
                        </span>
                      ) : (
                        <span className="inline-flex items-center gap-1 font-semibold text-[#6EE7B7]">
                          <CheckCircle2 className="h-3 w-3" />
                          {t.upToDateBadge}
                        </span>
                      )}
                    </div>

                    <div className="truncate font-display text-sm font-bold text-white">
                      {series.title}
                    </div>

                    {nextLabel && (
                      <div className="flex items-center gap-1 truncate text-[11px] text-[#FDE68A]">
                        <CalendarClock className="h-3 w-3 shrink-0" />
                        <span className="truncate">{nextLabel}</span>
                      </div>
                    )}

                    <div className="flex flex-wrap items-center gap-2 pt-1">
                      {missing > 0 && (
                        <button
                          type="button"
                          onClick={() => onCompleteSeriesMissing(series)}
                          className="cinema-btn-gold h-8 px-3 text-[11.5px]"
                        >
                          <FolderDown className="h-3.5 w-3.5" />
                          <span>{t.completeMissingBtn(missing)}</span>
                        </button>
                      )}

                      <button
                        type="button"
                        onClick={() =>
                          onToggleSeriesAutoSync(
                            series,
                            !series.autoSyncEnabled,
                          )
                        }
                        className={
                          series.autoSyncEnabled
                            ? "anime-btn-ivory h-8 px-3 text-[11.5px]"
                            : "anime-btn-ghost h-8 px-3 text-[11.5px]"
                        }
                      >
                        <FolderCheck className="h-3.5 w-3.5" />
                        <span>
                          {series.autoSyncEnabled
                            ? t.autoDownloadToggleOn
                            : t.autoDownloadToggleOff}
                        </span>
                      </button>

                      {series.folderExists && (
                        <button
                          type="button"
                          onClick={() => onOpenFolder(series.folderPath)}
                          className="anime-btn-ghost h-8 px-2.5 text-[11.5px]"
                        >
                          <FolderOpen className="h-3.5 w-3.5" />
                          <span>{t.openFolderBtn}</span>
                        </button>
                      )}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Quick Magnet Input */}
      <form
        onSubmit={handleManualSubmit}
        className="yozora-stage flex flex-col gap-3 rounded-2xl p-4 sm:flex-row"
      >
        <div className="relative flex-1">
          <Magnet className="pointer-events-none absolute top-1/2 left-3.5 z-10 h-4 w-4 -translate-y-1/2 text-[#9DA6C2]" />
          <input
            type="text"
            value={magnetInput}
            onChange={(e) => setMagnetInput(e.target.value)}
            placeholder={
              lang === "pt-BR"
                ? "Colar link magnet:?xt=... ou URL .torrent..."
                : "Paste magnet:?xt=... link or .torrent URL..."
            }
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A]/80 pr-3 pl-10 text-xs text-white placeholder-[#858EA8]"
          />
        </div>
        <input
          type="text"
          value={titleInput}
          onChange={(e) => setTitleInput(e.target.value)}
          placeholder={
            lang === "pt-BR"
              ? "Nome da pasta do anime (opcional)"
              : "Anime folder name (optional)"
          }
          className="h-10 rounded-xl border border-white/15 bg-[#090D1A]/80 px-3.5 text-xs text-white placeholder-[#858EA8] sm:w-64"
        />
        <button
          type="submit"
          disabled={adding || !magnetInput.trim()}
          className="anime-btn-crimson h-10 px-5 text-xs"
        >
          <Plus className="h-4 w-4" />
          <span>{lang === "pt-BR" ? "Enfileirar" : "Enqueue"}</span>
        </button>
      </form>

      {/* Strict 1-at-a-Time Sequential Queue */}
      {items.length === 0 ? (
        <div className="yozora-stage flex flex-col items-center justify-center gap-3 rounded-2xl px-6 py-14 text-center">
          <HardDriveDownload
            className="h-10 w-10 text-[#FF6B8B]"
            strokeWidth={1.6}
          />
          <h2 className="font-display text-lg font-bold text-white">
            {t.emptyQueueTitle}
          </h2>
          <p className="max-w-md text-sm text-[#9DA6C2]">{t.emptyQueueDesc}</p>
        </div>
      ) : (
        <div className="space-y-3">
          {items.map((item) => {
            const st = statusBadge(item);
            const pct = Math.min(Math.max(item.progressPercent, 0), 100);
            return (
              <div
                key={item.id}
                className="yozora-stage flex flex-col gap-4 rounded-2xl p-4 sm:flex-row sm:items-center"
              >
                {item.coverUrl && (
                  <img
                    src={item.coverUrl}
                    alt={item.animeTitle}
                    className="hidden h-22 w-16 shrink-0 rounded-lg object-cover sm:block"
                  />
                )}

                <div className="min-w-0 flex-1 space-y-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span
                      className={`rounded px-2 py-0.5 text-[11px] font-semibold ${st.classes}`}
                    >
                      {st.label}
                    </span>
                    <span className="font-display text-sm font-bold text-white">
                      {item.animeTitle}
                    </span>
                    {item.episodeLabel && (
                      <span className="text-xs text-[#9DA6C2]">
                        · {item.episodeLabel}
                      </span>
                    )}
                  </div>

                  <div className="truncate font-mono text-[11px] text-[#9DA6C2]">
                    {item.name}
                  </div>

                  <div className="h-2 w-full overflow-hidden rounded-full bg-white/10">
                    <div
                      className="h-full origin-left rounded-full bg-[#FF2E63] transition-transform duration-300"
                      style={{ transform: `scaleX(${pct / 100})` }}
                    />
                  </div>

                  <div className="flex flex-wrap items-center gap-4 font-mono text-[11px] text-[#C5CBE0]">
                    <span>
                      {pct.toFixed(1)}% ({formatBytes(item.progressBytes)} /{" "}
                      {formatBytes(item.totalBytes)})
                    </span>
                    {item.downloadSpeedBps > 0 && (
                      <span className="text-[#6EE7B7]">
                        ↓ {formatSpeed(item.downloadSpeedBps)}
                      </span>
                    )}
                    <span className="inline-flex items-center gap-1">
                      <Users className="h-3 w-3" />
                      {item.peersConnected} peers
                    </span>
                    {item.state === "downloading" && item.etaLabel && (
                      <span>ETA: {item.etaLabel}</span>
                    )}
                  </div>

                  {item.errorMessage && (
                    <div className="text-xs text-[#FF9EB5]">
                      {item.errorMessage}
                    </div>
                  )}
                </div>

                {/* Controls */}
                <div className="flex shrink-0 items-center gap-2">
                  {item.state === "paused" || item.state === "queued" ? (
                    <button
                      type="button"
                      onClick={() => onResume(item.id)}
                      className="anime-btn-crimson h-9 px-3 text-xs"
                    >
                      <Play className="h-3.5 w-3.5" />
                      <span>{t.downloadNowBtn}</span>
                    </button>
                  ) : item.state !== "completed" ? (
                    <button
                      type="button"
                      onClick={() => onPause(item.id)}
                      className="anime-btn-ghost h-9 px-3 text-xs"
                    >
                      <Pause className="h-3.5 w-3.5" />
                      <span>{t.pauseBtn}</span>
                    </button>
                  ) : null}

                  <button
                    type="button"
                    onClick={() => onOpenFolder(item.outputFolder)}
                    className="anime-btn-ghost h-9 px-3 text-xs"
                  >
                    <FolderOpen className="h-3.5 w-3.5" />
                    <span>{t.openFolderBtn}</span>
                  </button>

                  <button
                    type="button"
                    onClick={() => onRemove(item.id, false)}
                    className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-[#FF2E63] hover:text-white"
                  >
                    <Trash2 className="h-4 w-4" />
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
