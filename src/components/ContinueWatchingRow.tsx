// "Continuar assistindo": o episódio mais recente de cada obra, retomando no
// segundo exato em que parou. Animes na aba Explorar; Filmes | Séries no Cinema.

import { useCallback, useEffect, useState } from "react";
import { Play, X } from "lucide-react";
import { api } from "../lib/tauri";
import type { AppLanguage } from "../lib/i18n";
import type { LibraryEntry } from "../types/anime";
import type { PlayerLaunch, WatchCategory, WatchProgress } from "../types/player";

interface ContinueWatchingRowProps {
  lang: AppLanguage;
  /** Uma categoria = linha simples; mais de uma = abas (ex.: Filmes | Séries). Passe um array estável. */
  categories: WatchCategory[];
  accent?: "crimson" | "gold";
  onPlay: (launch: PlayerLaunch) => void;
  onLibraryEntryUpdated?: (entry: LibraryEntry) => void;
}

function clock(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${r}` : `${m}:${r}`;
}

export function ContinueWatchingRow({
  lang,
  categories,
  accent = "crimson",
  onPlay,
  onLibraryEntryUpdated,
}: ContinueWatchingRowProps) {
  const pt = lang === "pt-BR";
  const [lists, setLists] = useState<Partial<Record<WatchCategory, WatchProgress[]>>>({});
  const [tab, setTab] = useState<WatchCategory>(categories[0]);
  const color = accent === "gold" ? "#F59E0B" : "#FF2E63";

  const load = useCallback(async () => {
    const pairs = await Promise.all(
      categories.map(async (c) => [c, await api.watchContinueList(c).catch(() => [] as WatchProgress[])] as const),
    );
    setLists(Object.fromEntries(pairs));
  }, [categories]);

  // Carrega ao montar e sempre que o player fecha (a posição exata já foi gravada).
  useEffect(() => {
    void load();
    const un = api.onPlayerClosed(() => void load());
    return () => void un.then((f) => f());
  }, [load]);

  const withItems = categories.filter((c) => (lists[c]?.length ?? 0) > 0);
  if (withItems.length === 0) return null;
  const current = withItems.includes(tab) ? tab : withItems[0];
  const items = lists[current] ?? [];

  const label = (c: WatchCategory) =>
    c === "anime" ? (pt ? "Animes" : "Anime") : c === "movie" ? (pt ? "Filmes" : "Movies") : pt ? "Séries" : "Series";

  const play = (p: WatchProgress) => {
    if (!p.reopen) return;
    const unit = p.reopen.watchedUnit;
    onPlay({
      ...p.reopen,
      startAt: p.position,
      onWatched:
        unit && onLibraryEntryUpdated
          ? () => {
              void api.libraryToggleUnit(unit).then(onLibraryEntryUpdated).catch(() => {});
            }
          : undefined,
    });
  };

  const remove = async (p: WatchProgress) => {
    await api.watchHistoryRemove(p.key).catch(() => false);
    void load();
  };

  return (
    <section className="space-y-3" data-testid="continue-watching">
      <div className="flex flex-wrap items-center gap-3">
        <h2 className="text-lg font-bold text-white">{pt ? "Continuar assistindo" : "Continue watching"}</h2>
        {categories.length > 1 && (
          <div className="flex gap-1 rounded-full border border-white/10 bg-white/[0.04] p-1">
            {categories.map((c) => {
              const n = lists[c]?.length ?? 0;
              const active = current === c;
              return (
                <button
                  key={c}
                  type="button"
                  disabled={n === 0}
                  onClick={() => setTab(c)}
                  style={active ? { backgroundColor: color } : undefined}
                  className={`rounded-full px-3 py-1 text-xs font-semibold transition ${
                    active ? "text-black" : "text-[#C5CBE0] hover:bg-white/10 disabled:cursor-default disabled:opacity-40"
                  }`}
                >
                  {label(c)}
                  {n > 0 ? ` (${n})` : ""}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div className="flex gap-3 overflow-x-auto pb-2">
        {items.map((p) => {
          const frac = Math.min(1, p.position / Math.max(1, p.duration));
          return (
            <div
              key={p.key}
              className="group relative w-36 shrink-0 overflow-hidden rounded-xl border border-white/10 bg-[#0B0F1A] sm:w-40"
            >
              <button type="button" onClick={() => play(p)} className="block w-full cursor-pointer text-left">
                <div className="relative aspect-[2/3] w-full overflow-hidden bg-black">
                  {p.coverUrl && (
                    <img
                      src={p.coverUrl}
                      alt=""
                      loading="lazy"
                      className="h-full w-full object-cover opacity-85 transition group-hover:scale-[1.03] group-hover:opacity-100"
                    />
                  )}
                  <span className="absolute inset-0 flex items-center justify-center opacity-0 transition group-hover:opacity-100">
                    <span className="rounded-full bg-black/65 p-3">
                      <Play className="h-6 w-6 text-white" />
                    </span>
                  </span>
                  <div className="absolute right-0 bottom-0 left-0 h-1.5 bg-white/20">
                    <div className="h-full" style={{ width: `${frac * 100}%`, backgroundColor: color }} />
                  </div>
                </div>
                <div className="space-y-0.5 p-2">
                  <div className="truncate text-xs font-semibold text-white" title={p.title}>
                    {p.title}
                  </div>
                  {p.subtitle && <div className="truncate text-[11px] text-[#C5CBE0]">{p.subtitle}</div>}
                  <div className="text-[11px] text-[#9DA6C2]">
                    {pt ? "Parou em" : "Stopped at"} {clock(p.position)}
                    <span className="opacity-60"> / {clock(p.duration)}</span>
                  </div>
                </div>
              </button>
              <button
                type="button"
                onClick={() => void remove(p)}
                title={pt ? "Tirar do Continuar assistindo" : "Remove from Continue watching"}
                className="absolute top-1.5 right-1.5 cursor-pointer rounded-full bg-black/65 p-1 text-white/80 opacity-0 transition group-hover:opacity-100 hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </section>
  );
}
