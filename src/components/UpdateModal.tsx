import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Download, PartyPopper, Sparkles, X } from "lucide-react";
import type { AppLanguage } from "../lib/i18n";
import { api, formatBytes } from "../lib/tauri";
import type { UpdateInfo, UpdateProgress } from "../types/player";

interface Props {
  lang: AppLanguage;
  info: UpdateInfo | null;
  /** "update" = há versão nova (SIM/NÃO); "whatsNew" = acabou de atualizar. */
  mode: "update" | "whatsNew";
  onClose: () => void;
}

function fmtDate(iso: string, pt: boolean): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleDateString(pt ? "pt-BR" : "en-US");
}

/** Aviso de atualização: changelog + SIM (atualiza e reinicia) / NÃO (avisa de novo na próxima abertura). */
export function UpdateModal({ lang, info, mode, onClose }: Props) {
  const pt = lang === "pt-BR";
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!installing) return;
    const un = api.onUpdateProgress(setProgress);
    return () => void un.then((f) => f());
  }, [installing]);

  const yes = async () => {
    if (!info) return;
    setInstalling(true);
    setError(null);
    try {
      await api.updateInstall(info);
    } catch (e) {
      setError(String(e));
      setInstalling(false);
    }
  };

  const pct = progress && progress.total > 0 ? Math.round((progress.received / progress.total) * 100) : 0;

  return (
    <AnimatePresence>
      {info && (
        <motion.div
          className="fixed inset-0 z-[260] flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            className="yozora-stage flex max-h-[85vh] w-full max-w-lg flex-col gap-4 rounded-2xl border border-white/15 p-6"
            initial={{ scale: 0.96, y: 10 }}
            animate={{ scale: 1, y: 0 }}
          >
            <div className="flex items-start gap-3">
              <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-[#FF2E63]/20 text-[#FF6B8B]">
                {mode === "update" ? <Sparkles className="h-5 w-5" /> : <PartyPopper className="h-5 w-5" />}
              </div>
              <div className="min-w-0 flex-1">
                <h2 className="font-display text-lg font-bold text-white">
                  {mode === "update"
                    ? pt
                      ? `Nova versão disponível: ${info.version}`
                      : `New version available: ${info.version}`
                    : pt
                      ? `Atualizado para ${info.version}`
                      : `Updated to ${info.version}`}
                </h2>
                <p className="text-xs text-[#9DA6C2]">
                  {fmtDate(info.publishedAt, pt)}
                  {info.prerelease ? " · beta" : ""}
                  {mode === "update" && info.fullSize > 0 ? ` · ${pt ? "até" : "up to"} ${formatBytes(info.fullSize)}` : ""}
                </p>
              </div>
              {mode === "whatsNew" && (
                <button type="button" onClick={onClose} className="text-[#9DA6C2] hover:text-white" aria-label={pt ? "Fechar" : "Close"}>
                  <X className="h-5 w-5" />
                </button>
              )}
            </div>

            <div className="min-h-0 flex-1 space-y-3 overflow-auto pr-1">
              {info.sections.length > 0 ? (
                info.sections.map((s) => (
                  <section key={s.title} className="space-y-1">
                    <h3 className="text-sm font-semibold text-white">{s.title}</h3>
                    <ul className="list-disc space-y-0.5 pl-5 text-sm text-[#C5CBE0]">
                      {s.items.map((it, i) => (
                        <li key={i}>{it}</li>
                      ))}
                    </ul>
                  </section>
                ))
              ) : (
                <p className="text-sm whitespace-pre-wrap text-[#C5CBE0]">{info.notes || (pt ? "Melhorias e correções." : "Improvements and fixes.")}</p>
              )}
            </div>

            {installing && (
              <div className="space-y-1">
                <div className="h-2 overflow-hidden rounded-full bg-white/10">
                  <div className="h-full bg-[#FF2E63] transition-[width]" style={{ width: `${pct}%` }} />
                </div>
                <p className="text-xs text-[#9DA6C2]">
                  {progress
                    ? `${pt ? "Baixando" : "Downloading"} ${progress.file} · ${formatBytes(progress.received)} / ${formatBytes(progress.total)}`
                    : pt
                      ? "Preparando…"
                      : "Preparing…"}
                </p>
              </div>
            )}
            {error && <p className="text-sm break-words text-[#FF9EB5]">{error}</p>}

            {mode === "update" ? (
              <div className="flex justify-end gap-2">
                <button type="button" disabled={installing} onClick={onClose} className="anime-btn-ghost h-10 px-5 text-xs disabled:opacity-40">
                  {pt ? "Não, agora não" : "No, not now"}
                </button>
                <button type="button" disabled={installing} onClick={() => void yes()} className="anime-btn-crimson h-10 px-5 text-xs disabled:opacity-60">
                  <Download className="h-4 w-4" />
                  <span>{installing ? (pt ? "Atualizando…" : "Updating…") : pt ? "Sim, atualizar" : "Yes, update"}</span>
                </button>
              </div>
            ) : (
              <div className="flex justify-end">
                <button type="button" onClick={onClose} className="anime-btn-crimson h-10 px-5 text-xs">
                  {pt ? "Legal!" : "Nice!"}
                </button>
              </div>
            )}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
