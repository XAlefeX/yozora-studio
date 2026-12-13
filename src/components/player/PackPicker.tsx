// Escolher o episódio de um pacote (temporada/série inteira num torrent só).
// A lista vem do próprio torrent (só metadados) já na ordem de assistir.

import { useEffect, useMemo, useState } from "react";
import { Loader2, Play, X } from "lucide-react";
import { api } from "../../lib/tauri";
import { isMultiSeason, packEpisodeLabel } from "../../lib/pack";
import type { AppLanguage } from "../../lib/i18n";
import type { PackEpisode, PackListing, PlayerSource } from "../../types/player";

interface PackPickerProps {
  lang: AppLanguage;
  title: string;
  load: () => Promise<PackListing>;
  /** É o mesmo torrent? Usado para achar no histórico onde você parou. */
  sameTorrent: (src: PlayerSource) => boolean;
  onPick: (ep: PackEpisode, all: PackEpisode[]) => void;
  onClose: () => void;
}

function sizeLabel(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;
}

function clock(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${r}` : `${m}:${r}`;
}

export function PackPicker({ lang, title, load, sameTorrent, onPick, onClose }: PackPickerProps) {
  const pt = lang === "pt-BR";
  const [list, setList] = useState<PackEpisode[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [resume, setResume] = useState<{ fileId: number; position: number } | null>(null);
  const [filter, setFilter] = useState("");

  useEffect(() => {
    let alive = true;
    load()
      .then((l) => {
        if (!alive) return;
        // Torrent de um vídeo só: não há o que escolher.
        if (l.episodes.length === 1) onPick(l.episodes[0], l.episodes);
        else if (l.episodes.length === 0) setError(pt ? "Este torrent não tem arquivo de vídeo." : "This torrent has no video file.");
        else setList(l.episodes);
      })
      .catch((e) => alive && setError(String(e)));
    api
      .watchProgressList()
      .then((all) => {
        const hit = all.find((p) => p.reopen && !p.finished && sameTorrent(p.reopen.source));
        const src = hit?.reopen?.source;
        const fid = src && src.kind !== "file" ? src.fileId : null;
        if (alive && hit && fid != null) setResume({ fileId: fid, position: hit.position });
      })
      .catch(() => {});
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => {
      alive = false;
      window.removeEventListener("keydown", onKey);
    };
    // Carrega uma vez ao abrir.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const multi = list ? isMultiSeason(list) : false;
  const groups = useMemo(() => {
    if (!list) return [];
    const q = filter.trim().toLowerCase();
    const match = (e: PackEpisode) =>
      !q || (e.episode != null && String(e.episode).startsWith(q.replace(/^0+/, ""))) || e.name.toLowerCase().includes(q);
    const out: Array<{ key: string; title: string; items: PackEpisode[] }> = [];
    for (const e of list.filter(match)) {
      const key = e.extra ? "extras" : multi ? `s${e.season ?? 0}` : "eps";
      const groupTitle = e.extra
        ? "Extras"
        : multi
          ? `${pt ? "Temporada" : "Season"} ${e.season ?? "?"}`
          : pt
            ? "Episódios"
            : "Episodes";
      const g = out.find((x) => x.key === key);
      if (g) g.items.push(e);
      else out.push({ key, title: groupTitle, items: [e] });
    }
    return out;
  }, [list, filter, multi, pt]);

  const first = list?.find((e) => !e.extra) ?? list?.[0];
  const resumeEp = resume && list ? list.find((e) => e.fileId === resume.fileId) : undefined;
  const mainCount = list?.filter((e) => !e.extra).length ?? 0;
  const extraCount = (list?.length ?? 0) - mainCount;
  const pick = (e: PackEpisode) => list && onPick(e, list);

  return (
    <div className="fixed inset-0 z-[175] flex items-center justify-center bg-black/70 p-4" onClick={onClose}>
      <div
        className="flex max-h-[86vh] w-[min(660px,94vw)] flex-col overflow-hidden rounded-2xl border border-white/10 bg-[#0B0F1A] text-white shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-start gap-3 border-b border-white/10 px-5 py-4">
          <div className="min-w-0 flex-1">
            <div className="text-xs text-[#9DA6C2]">{pt ? "Escolha o episódio" : "Pick the episode"}</div>
            <div className="font-display truncate text-base font-bold">{title}</div>
            {list && (
              <div className="text-xs text-[#9DA6C2]">
                {mainCount} {pt ? "episódios" : "episodes"}
                {extraCount > 0 ? ` · ${extraCount} extras` : ""}
              </div>
            )}
          </div>
          <button type="button" onClick={onClose} className="rounded-lg p-1.5 text-[#C5CBE0] hover:bg-white/10" title={pt ? "Fechar" : "Close"}>
            <X className="h-4 w-4" />
          </button>
        </div>

        {!list && !error && (
          <div className="flex items-center gap-3 px-5 py-8 text-sm text-[#C5CBE0]">
            <Loader2 className="h-5 w-5 animate-spin text-[#FF2E63]" />
            {pt ? "Lendo a lista de episódios do torrent (alguns segundos)…" : "Reading the torrent's episode list…"}
          </div>
        )}
        {error && <div className="px-5 py-6 text-sm break-words text-[#FF8FA8]">{error}</div>}

        {list && (
          <>
            <div className="flex flex-wrap items-center gap-2 border-b border-white/10 px-5 py-3">
              {first && (
                <button type="button" onClick={() => pick(first)} className="anime-btn-ghost h-9 px-3 text-xs">
                  <Play className="h-3.5 w-3.5" />
                  <span>
                    {pt ? "Começar do " : "Start from "}
                    {packEpisodeLabel(first, pt, multi)}
                  </span>
                </button>
              )}
              {resumeEp && resume && (
                <button type="button" onClick={() => pick(resumeEp)} className="anime-btn-crimson h-9 px-3 text-xs">
                  <Play className="h-3.5 w-3.5" />
                  <span>
                    {pt ? "Continuar: " : "Continue: "}
                    {packEpisodeLabel(resumeEp, pt, multi)} ({clock(resume.position)})
                  </span>
                </button>
              )}
              <input
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                placeholder={pt ? "Ir para o episódio…" : "Go to episode…"}
                className="ml-auto h-9 w-40 rounded-lg border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
              />
            </div>
            <div className="flex-1 overflow-y-auto px-3 py-2">
              {groups.map((g) => (
                <div key={g.key} className="pb-2">
                  <div className="px-2 pt-2 pb-1 text-[11px] font-semibold tracking-wide text-[#9DA6C2] uppercase">{g.title}</div>
                  {g.items.map((e) => (
                    <button
                      key={e.fileId}
                      type="button"
                      onClick={() => pick(e)}
                      className={`flex w-full items-center gap-3 rounded-lg px-2 py-1.5 text-left text-xs hover:bg-white/10 ${
                        resumeEp?.fileId === e.fileId ? "bg-[#FF2E63]/15" : ""
                      }`}
                    >
                      <span className="w-28 shrink-0 font-semibold">{packEpisodeLabel(e, pt, multi)}</span>
                      <span className="min-w-0 flex-1 truncate text-[#9DA6C2]" title={e.name}>
                        {e.name}
                      </span>
                      <span className="shrink-0 font-mono text-[11px] text-[#9DA6C2]">{sizeLabel(e.size)}</span>
                    </button>
                  ))}
                </div>
              ))}
              {groups.length === 0 && (
                <div className="px-2 py-6 text-center text-xs text-[#9DA6C2]">{pt ? "Nenhum episódio com esse número." : "No episode matches."}</div>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
