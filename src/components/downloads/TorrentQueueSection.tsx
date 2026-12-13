import { useMemo, useState } from "react";
import {
  CheckCheck,
  FolderOpen,
  HardDriveDownload,
  ListX,
  Magnet,
  Pause,
  Play,
  PlayCircle,
  Plus,
  Trash2,
  Users,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../../lib/i18n";
import { formatBytes, formatSpeed, toCachedCoverUrl } from "../../lib/tauri";
import type { P2pDownloadItem } from "../../types/anime";
import { useConfirm } from "../ConfirmDialog";

type QueueFilter = "all" | "active" | "queued" | "completed" | "error";

const FILTERS: QueueFilter[] = ["all", "active", "queued", "completed", "error"];

function matchesFilter(filter: QueueFilter, item: P2pDownloadItem): boolean {
  switch (filter) {
    case "active":
      return item.state === "downloading" || item.state === "initializing";
    case "queued":
      return item.state === "queued" || item.state === "paused";
    case "completed":
      return item.state === "completed";
    case "error":
      return item.state === "error";
    default:
      return true;
  }
}

export interface TorrentQueueSectionProps {
  lang: AppLanguage;
  /** Já ordenados pelo backend: ativos → fila → pausados → erros → concluídos (recentes primeiro). */
  items: P2pDownloadItem[];
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onRemove: (id: number, deleteFiles: boolean) => void;
  onOpenFolder: (path: string) => void;
  onClearCompleted: () => void;
  onAddManualMagnet: (magnet: string, title: string) => Promise<void>;
  /** Abre no player embutido (concluído ou baixando). */
  onWatch?: (item: P2pDownloadItem) => void;
}

/** Fila de torrents + concluídos, no topo da aba Downloads. */
export function TorrentQueueSection({
  lang,
  items,
  onPause,
  onResume,
  onRemove,
  onOpenFolder,
  onClearCompleted,
  onAddManualMagnet,
  onWatch,
}: TorrentQueueSectionProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";
  const { ask, dialog } = useConfirm();
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [magnetInput, setMagnetInput] = useState("");
  const [titleInput, setTitleInput] = useState("");
  const [adding, setAdding] = useState(false);

  const counts = useMemo(() => {
    const c: Record<QueueFilter, number> = { all: items.length, active: 0, queued: 0, completed: 0, error: 0 };
    for (const it of items) {
      for (const f of FILTERS) if (f !== "all" && matchesFilter(f, it)) c[f] += 1;
    }
    return c;
  }, [items]);

  const visible = items.filter((it) => matchesFilter(filter, it));

  const filterLabel: Record<QueueFilter, string> = pt
    ? { all: "Todos", active: "Baixando", queued: "Fila", completed: "Concluídos", error: "Erros" }
    : { all: "All", active: "Downloading", queued: "Queue", completed: "Completed", error: "Errors" };

  const statusBadge = (item: P2pDownloadItem): { label: string; classes: string } => {
    switch (item.state) {
      case "completed":
        return { label: t.completedBadge, classes: "bg-[#10B981]/20 text-[#6EE7B7]" };
      case "queued":
        return { label: t.queuePositionBadge(item.queuePosition ?? 1), classes: "bg-[#38BDF8]/20 text-[#7DD3FC]" };
      case "paused":
        return { label: t.pausedBadge, classes: "bg-white/10 text-[#C5CBE0]" };
      case "error":
        return { label: t.errorBadge, classes: "bg-[#FF2E63]/25 text-[#FF9EB5]" };
      case "initializing":
        return { label: t.connectingPeersBadge, classes: "bg-[#FBBF24]/20 text-[#FDE68A]" };
      default:
        return { label: t.downloadingSingleBadge, classes: "bg-[#FF2E63] text-white" };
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

  const confirmTrash = async (item: P2pDownloadItem) => {
    const label = `${item.animeTitle}${item.episodeLabel ? ` · ${item.episodeLabel}` : ""}`;
    const ok = await ask({
      title: pt ? "Apagar os arquivos deste download?" : "Delete this download's files?",
      message: (
        <>
          <strong className="text-white">{label}</strong>
          <br />
          {pt
            ? "O torrent sai da lista e os arquivos vão para a Lixeira do Windows (dá para restaurar)."
            : "The torrent leaves the list and its files go to the Windows Recycle Bin (restorable)."}
        </>
      ),
      confirmLabel: pt ? "Mover para a Lixeira" : "Move to Recycle Bin",
      cancelLabel: pt ? "Cancelar" : "Cancel",
      danger: true,
    });
    if (ok) onRemove(item.id, true);
  };

  return (
    <section className="space-y-3">
      {dialog}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="font-display flex items-center gap-2 text-base font-bold text-white sm:text-lg">
          <HardDriveDownload className="h-5 w-5 text-[#FF6B8B]" />
          {pt ? "Fila & Concluídos" : "Queue & Completed"}
        </h2>
        <div className="flex flex-wrap items-center gap-1.5">
          {FILTERS.map((f) => (
            <button
              key={f}
              type="button"
              onClick={() => setFilter(f)}
              className={`h-8 rounded-lg px-3 text-xs font-semibold transition-colors ${
                filter === f ? "bg-[#FF2E63] text-white" : "bg-white/[0.06] text-[#C5CBE0] hover:bg-white/10"
              }`}
            >
              {filterLabel[f]} <span className="opacity-70">{counts[f]}</span>
            </button>
          ))}
          <button
            type="button"
            disabled={counts.completed === 0}
            onClick={onClearCompleted}
            title={pt ? "Tira os concluídos da lista (os arquivos ficam)" : "Removes completed items from the list (files stay)"}
            className="anime-btn-ghost h-8 px-3 text-xs disabled:opacity-40"
          >
            <CheckCheck className="h-3.5 w-3.5" />
            <span>{pt ? "Limpar concluídos" : "Clear completed"}</span>
          </button>
        </div>
      </div>

      <form onSubmit={handleManualSubmit} className="yozora-stage flex flex-col gap-3 rounded-2xl p-4 sm:flex-row">
        <div className="relative flex-1">
          <Magnet className="pointer-events-none absolute top-1/2 left-3.5 z-10 h-4 w-4 -translate-y-1/2 text-[#9DA6C2]" />
          <input
            type="text"
            value={magnetInput}
            onChange={(e) => setMagnetInput(e.target.value)}
            placeholder={pt ? "Colar link magnet:?xt=... ou URL .torrent..." : "Paste magnet:?xt=... link or .torrent URL..."}
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A]/80 pr-3 pl-10 text-xs text-white placeholder-[#858EA8]"
          />
        </div>
        <input
          type="text"
          value={titleInput}
          onChange={(e) => setTitleInput(e.target.value)}
          placeholder={pt ? "Nome da pasta do anime (opcional)" : "Anime folder name (optional)"}
          className="h-10 rounded-xl border border-white/15 bg-[#090D1A]/80 px-3.5 text-xs text-white placeholder-[#858EA8] sm:w-64"
        />
        <button type="submit" disabled={adding || !magnetInput.trim()} className="anime-btn-crimson h-10 px-5 text-xs">
          <Plus className="h-4 w-4" />
          <span>{pt ? "Enfileirar" : "Enqueue"}</span>
        </button>
      </form>

      {visible.length === 0 ? (
        <div className="yozora-stage flex flex-col items-center justify-center gap-3 rounded-2xl px-6 py-10 text-center">
          <HardDriveDownload className="h-10 w-10 text-[#FF6B8B]" strokeWidth={1.6} />
          <h3 className="font-display text-lg font-bold text-white">
            {items.length === 0 ? t.emptyQueueTitle : pt ? "Nada neste filtro" : "Nothing in this filter"}
          </h3>
          {items.length === 0 && <p className="max-w-md text-sm text-[#9DA6C2]">{t.emptyQueueDesc}</p>}
        </div>
      ) : (
        <div className="space-y-3">
          {visible.map((item) => {
            const st = statusBadge(item);
            const pct = Math.min(Math.max(item.progressPercent, 0), 100);
            const canWatch = !!onWatch && (item.state === "completed" || item.progressBytes > 0);
            return (
              <div key={item.id} className="yozora-stage flex flex-col gap-4 rounded-2xl p-4 sm:flex-row sm:items-center">
                {item.coverUrl && (
                  <img
                    src={toCachedCoverUrl(item.coverUrl, { title: item.animeTitle, kind: "anime" })}
                    alt={item.animeTitle}
                    loading="lazy"
                    className="hidden h-22 w-16 shrink-0 rounded-lg object-cover sm:block"
                  />
                )}
                <div className="min-w-0 flex-1 space-y-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className={`rounded px-2 py-0.5 text-[11px] font-semibold ${st.classes}`}>{st.label}</span>
                    <span className="font-display text-sm font-bold text-white">{item.animeTitle}</span>
                    {item.episodeLabel && <span className="text-xs text-[#9DA6C2]">· {item.episodeLabel}</span>}
                  </div>
                  <div className="truncate font-mono text-[11px] text-[#9DA6C2]">{item.name}</div>
                  <div className="h-2 w-full overflow-hidden rounded-full bg-white/10">
                    <div
                      className="h-full origin-left rounded-full bg-[#FF2E63] transition-transform duration-300"
                      style={{ transform: `scaleX(${pct / 100})` }}
                    />
                  </div>
                  <div className="flex flex-wrap items-center gap-4 font-mono text-[11px] text-[#C5CBE0]">
                    <span>
                      {pct.toFixed(1)}% ({formatBytes(item.progressBytes)} / {formatBytes(item.totalBytes)})
                    </span>
                    {item.downloadSpeedBps > 0 && <span className="text-[#6EE7B7]">↓ {formatSpeed(item.downloadSpeedBps)}</span>}
                    {item.state !== "completed" && (
                      <span className="inline-flex items-center gap-1">
                        <Users className="h-3 w-3" />
                        {item.peersConnected} peers
                      </span>
                    )}
                    {item.state === "downloading" && item.etaLabel && <span>ETA: {item.etaLabel}</span>}
                  </div>
                  {item.errorMessage && <div className="text-xs text-[#FF9EB5]">{item.errorMessage}</div>}
                </div>
                <div className="flex shrink-0 flex-wrap items-center gap-2">
                  {canWatch && (
                    <button type="button" onClick={() => onWatch?.(item)} className="anime-btn-crimson h-9 px-3 text-xs">
                      <PlayCircle className="h-3.5 w-3.5" />
                      <span>{pt ? "Assistir" : "Watch"}</span>
                    </button>
                  )}
                  {item.state === "paused" || item.state === "queued" ? (
                    <button type="button" onClick={() => onResume(item.id)} className="anime-btn-ghost h-9 px-3 text-xs">
                      <Play className="h-3.5 w-3.5" />
                      <span>{t.downloadNowBtn}</span>
                    </button>
                  ) : item.state !== "completed" ? (
                    <button type="button" onClick={() => onPause(item.id)} className="anime-btn-ghost h-9 px-3 text-xs">
                      <Pause className="h-3.5 w-3.5" />
                      <span>{t.pauseBtn}</span>
                    </button>
                  ) : null}
                  <button type="button" onClick={() => onOpenFolder(item.outputFolder)} className="anime-btn-ghost h-9 px-3 text-xs">
                    <FolderOpen className="h-3.5 w-3.5" />
                    <span>{t.openFolderBtn}</span>
                  </button>
                  <button
                    type="button"
                    title={pt ? "Remover da lista (mantém os arquivos)" : "Remove from list (keeps files)"}
                    onClick={() => onRemove(item.id, false)}
                    className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#C5CBE0] hover:bg-white/15"
                  >
                    <ListX className="h-4 w-4" />
                  </button>
                  <button
                    type="button"
                    title={pt ? "Apagar arquivos (Lixeira)" : "Delete files (Recycle Bin)"}
                    onClick={() => void confirmTrash(item)}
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
    </section>
  );
}
