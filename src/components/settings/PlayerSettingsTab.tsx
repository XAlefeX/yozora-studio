import { useEffect, useState } from "react";
import { CheckCircle2, History, PlayCircle, Trash2, XCircle } from "lucide-react";
import type { AppLanguage } from "../../lib/i18n";
import { api } from "../../lib/tauri";
import type { PlayerAvailability, PlayerSettings, WatchProgress } from "../../types/player";

interface Props {
  lang: AppLanguage;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
}

function fmtMin(s: number): string {
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
}

/** Aba "Player & Streaming": player embutido, onde o streaming guarda os dados e histórico. */
export function PlayerSettingsTab({ lang, onToast }: Props) {
  const pt = lang === "pt-BR";
  const [settings, setSettings] = useState<PlayerSettings | null>(null);
  const [avail, setAvail] = useState<PlayerAvailability | null>(null);
  const [history, setHistory] = useState<WatchProgress[]>([]);

  useEffect(() => {
    void api.appSettingsGet().then((s) => setSettings(s.player)).catch(() => {});
    void api.playerAvailability().then(setAvail).catch(() => {});
    void api.watchProgressList().then(setHistory).catch(() => {});
  }, []);

  const update = async (patch: Partial<PlayerSettings>) => {
    try {
      const next = await api.appSettingsSet({ player: patch });
      setSettings(next.player);
    } catch (err) {
      onToast(pt ? "Erro ao salvar" : "Save failed", String(err), "error");
    }
  };

  const removeHistory = async (key: string) => {
    await api.watchHistoryRemove(key).catch(() => false);
    setHistory((h) => h.filter((x) => x.key !== key));
  };

  if (!settings) return null;
  const card = "rounded-xl border border-white/10 bg-white/[0.04] p-4";
  const choice = (active: boolean) =>
    `rounded-xl border p-3 text-left transition-colors ${active ? "border-[#FF2E63] bg-[#FF2E63]/10" : "border-white/10 bg-white/[0.04] hover:bg-white/[0.08]"}`;

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h2 className="font-display flex items-center gap-2 text-lg font-bold text-white">
          <PlayCircle className="h-5 w-5 text-[#FF6B8B]" />
          {pt ? "Player & Streaming" : "Player & Streaming"}
        </h2>
        <p className="text-sm text-[#9DA6C2]">
          {pt
            ? "O vídeo toca dentro do Yozora (motor do mpv). Assistir sem baixar quase não usa disco."
            : "Video plays inside Yozora (mpv engine). Watching without downloading barely uses disk."}
        </p>
      </header>

      <div className={`${card} flex items-start gap-3`}>
        {avail?.available ? (
          <CheckCircle2 className="mt-0.5 h-5 w-5 shrink-0 text-[#10B981]" />
        ) : (
          <XCircle className="mt-0.5 h-5 w-5 shrink-0 text-[#FF6B8B]" />
        )}
        <div className="text-sm text-[#C5CBE0]">
          {avail?.available
            ? pt
              ? `Player pronto (libmpv API ${avail.version}).`
              : `Player ready (libmpv API ${avail.version}).`
            : (avail?.reason ?? (pt ? "Verificando o player…" : "Checking player…"))}
        </div>
      </div>

      <section className="space-y-2">
        <h3 className="text-sm font-semibold text-white">{pt ? "Onde guardar o vídeo enquanto assiste" : "Where to keep the video while watching"}</h3>
        <div className="grid gap-2 sm:grid-cols-3">
          {(
            [
              ["auto", pt ? "Automático" : "Automatic", pt ? "RAM quando o episódio cabe; senão, temporário apagado ao fechar." : "RAM when it fits; otherwise a temp file deleted on close."],
              ["ram", pt ? "Só RAM" : "RAM only", pt ? "Nunca grava no disco. Usa mais memória." : "Never writes to disk. Uses more memory."],
              ["disk", pt ? "Temporário no disco" : "Temp file", pt ? "Ocupa só o que já baixou e some ao fechar." : "Only what was downloaded; removed on close."],
            ] as const
          ).map(([id, label, desc]) => (
            <button key={id} type="button" className={choice(settings.storageMode === id)} onClick={() => void update({ storageMode: id })}>
              <div className="text-sm font-semibold text-white">{label}</div>
              <div className="text-xs text-[#9DA6C2]">{desc}</div>
            </button>
          ))}
        </div>
      </section>

      <section className="grid gap-4 sm:grid-cols-2">
        <label className="space-y-1.5 text-sm text-[#C5CBE0]">
          <span className="block font-semibold text-white">{pt ? "Baixar à frente" : "Download ahead"}</span>
          <select
            value={settings.bufferMinutes}
            onChange={(e) => void update({ bufferMinutes: Number(e.target.value) })}
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
          >
            {[1, 2, 3, 5, 10].map((m) => (
              <option key={m} value={m}>
                {m} min {m === 3 ? (pt ? "(recomendado)" : "(recommended)") : ""}
              </option>
            ))}
          </select>
          <span className="block text-xs text-[#9DA6C2]">
            {pt ? "Depois disso o download desacelera: só o necessário." : "After that, downloading slows down: only what's needed."}
          </span>
        </label>
        <label className="space-y-1.5 text-sm text-[#C5CBE0]">
          <span className="block font-semibold text-white">{pt ? "Melhorar imagem (Anime4K)" : "Enhance image (Anime4K)"}</span>
          <select
            value={settings.anime4k === "strong" ? "a-fast" : settings.anime4k}
            onChange={(e) => void update({ anime4k: e.target.value })}
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
          >
            <option value="off">{pt ? "Desligado" : "Off"}</option>
            <optgroup label={pt ? "Alta qualidade (placa dedicada)" : "High quality (dedicated GPU)"}>
              {(["a", "b", "c", "aa", "bb", "ca"] as const).map((m) => (
                <option key={m} value={`${m}-hq`}>
                  {pt ? "Modo" : "Mode"} {m.toUpperCase().split("").join("+")} (HQ)
                </option>
              ))}
            </optgroup>
            <optgroup label={pt ? "Rápido (qualquer placa)" : "Fast (any GPU)"}>
              {(["a", "b", "c", "aa", "bb", "ca"] as const).map((m) => (
                <option key={m} value={`${m}-fast`}>
                  {pt ? "Modo" : "Mode"} {m.toUpperCase().split("").join("+")} (Fast)
                </option>
              ))}
              <option value="light">{pt ? "Leve (placa fraca)" : "Light (weak GPU)"}</option>
            </optgroup>
          </select>
          <span className="block text-xs text-[#9DA6C2]">
            {pt
              ? "Os mesmos modos do menu do mpv. Também dá para trocar no botão direito sobre o vídeo."
              : "Same modes as the mpv menu. You can also switch them by right-clicking the video."}
          </span>
        </label>
        <label className="space-y-1.5 text-sm">
          <span className="block font-semibold text-white">{pt ? "Idiomas de áudio (ordem)" : "Audio languages (order)"}</span>
          <span className="block text-xs text-[#9DA6C2]">
            {pt
              ? "Padrão: português, depois inglês. Para anime em japonês com legenda, coloque jpn no começo."
              : "Default: Portuguese, then English. For Japanese audio with subtitles, put jpn first."}
          </span>
          <input
            defaultValue={settings.audioLangs}
            onBlur={(e) => e.target.value !== settings.audioLangs && void update({ audioLangs: e.target.value })}
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
          />
        </label>
        <label className="space-y-1.5 text-sm">
          <span className="block font-semibold text-white">{pt ? "Idiomas de legenda (ordem)" : "Subtitle languages (order)"}</span>
          <input
            defaultValue={settings.subLangs}
            onBlur={(e) => e.target.value !== settings.subLangs && void update({ subLangs: e.target.value })}
            className="h-10 w-full rounded-xl border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
          />
        </label>
      </section>

      <label className="flex cursor-pointer items-center gap-3 text-sm text-[#C5CBE0]">
        <input
          type="checkbox"
          checked={settings.pauseDownloads}
          onChange={(e) => void update({ pauseDownloads: e.target.checked })}
          className="h-4 w-4 accent-[#FF2E63]"
        />
        {pt ? "Pausar os outros downloads enquanto assiste (retomam ao fechar)" : "Pause other downloads while watching (resume on close)"}
      </label>

      <section className="space-y-2">
        <h3 className="flex items-center gap-2 text-sm font-semibold text-white">
          <History className="h-4 w-4" />
          {pt ? "Histórico de reprodução" : "Playback history"}
        </h3>
        {history.length === 0 ? (
          <p className="text-xs text-[#9DA6C2]">{pt ? "Nada assistido ainda." : "Nothing watched yet."}</p>
        ) : (
          <div className="space-y-1.5">
            {history.slice(0, 30).map((h) => (
              <div key={h.key} className="flex items-center gap-3 rounded-lg bg-white/[0.04] px-3 py-2 text-xs">
                <div className="min-w-0 flex-1">
                  <div className="truncate font-semibold text-white">{h.title}</div>
                  <div className="truncate text-[#9DA6C2]">
                    {h.subtitle ? `${h.subtitle} · ` : ""}
                    {h.finished ? (pt ? "assistido" : "watched") : `${fmtMin(h.position)} / ${fmtMin(h.duration)}`}
                  </div>
                </div>
                <button
                  type="button"
                  title={pt ? "Apagar do histórico" : "Remove from history"}
                  onClick={() => void removeHistory(h.key)}
                  className="flex h-7 w-7 items-center justify-center rounded-lg text-[#9DA6C2] hover:bg-[#FF2E63] hover:text-white"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
