import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Bug, Lightbulb, MessageCircle, Send, X } from "lucide-react";
import type { AppLanguage } from "../lib/i18n";
import { api } from "../lib/tauri";

interface Props {
  lang: AppLanguage;
  open: boolean;
  onClose: () => void;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
}

type Kind = "bug" | "feature" | "other";

/** "Relatar bug / Sugerir melhoria": abre a Issue do GitHub já preenchida. */
export function FeedbackModal({ lang, open, onClose, onToast }: Props) {
  const pt = lang === "pt-BR";
  const [kind, setKind] = useState<Kind>("bug");
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [steps, setSteps] = useState("");
  const [includeDiag, setIncludeDiag] = useState(true);
  const [diag, setDiag] = useState("");
  const [showDiag, setShowDiag] = useState(false);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    if (!open) return;
    void api.feedbackDiagnostics().then(setDiag).catch(() => setDiag(""));
  }, [open]);

  const submit = async () => {
    if (!title.trim() || !description.trim()) {
      onToast(pt ? "Falta preencher" : "Missing fields", pt ? "Escreva um título e a descrição." : "Add a title and a description.", "error");
      return;
    }
    setSending(true);
    try {
      const draft = await api.feedbackBuild({
        kind,
        title: title.trim(),
        description,
        steps,
        diagnostics: includeDiag ? diag : null,
      });
      if (draft.truncated) {
        await navigator.clipboard.writeText(draft.fullBody).catch(() => {});
        onToast(
          pt ? "Relatório copiado" : "Report copied",
          pt ? "Ficou grande: o texto completo está na área de transferência para colar na Issue." : "Too long for the link: full text is in your clipboard.",
          "info",
        );
      }
      await api.openExternalLink(draft.url);
      onToast(pt ? "Abrindo o GitHub" : "Opening GitHub", pt ? "Revise e clique em Submit new issue." : "Review and click Submit new issue.", "success");
      setTitle("");
      setDescription("");
      setSteps("");
      onClose();
    } catch (e) {
      onToast(pt ? "Não deu para abrir" : "Could not open", String(e), "error");
    } finally {
      setSending(false);
    }
  };

  const kinds: { id: Kind; label: string; icon: typeof Bug }[] = [
    { id: "bug", label: pt ? "Bug" : "Bug", icon: Bug },
    { id: "feature", label: pt ? "Sugestão" : "Suggestion", icon: Lightbulb },
    { id: "other", label: pt ? "Outro" : "Other", icon: MessageCircle },
  ];
  const input = "w-full rounded-xl border border-white/15 bg-[#090D1A]/80 px-3.5 py-2.5 text-sm text-white placeholder-[#858EA8]";

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          className="fixed inset-0 z-[260] flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={onClose}
        >
          <motion.div
            role="dialog"
            aria-modal="true"
            onClick={(e) => e.stopPropagation()}
            className="yozora-stage flex max-h-[90vh] w-full max-w-lg flex-col gap-4 overflow-auto rounded-2xl border border-white/15 p-6"
            initial={{ scale: 0.96, y: 10 }}
            animate={{ scale: 1, y: 0 }}
          >
            <div className="flex items-center justify-between">
              <h2 className="font-display text-lg font-bold text-white">
                {pt ? "Relatar bug ou sugerir melhoria" : "Report a bug or suggest an idea"}
              </h2>
              <button type="button" onClick={onClose} className="text-[#9DA6C2] hover:text-white" aria-label={pt ? "Fechar" : "Close"}>
                <X className="h-5 w-5" />
              </button>
            </div>
            <div className="flex gap-2">
              {kinds.map(({ id, label, icon: Icon }) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setKind(id)}
                  className={`flex h-9 flex-1 items-center justify-center gap-1.5 rounded-xl border text-xs font-semibold ${
                    kind === id ? "border-[#FF2E63] bg-[#FF2E63]/15 text-white" : "border-white/10 bg-white/[0.04] text-[#C5CBE0] hover:bg-white/[0.08]"
                  }`}
                >
                  <Icon className="h-3.5 w-3.5" />
                  {label}
                </button>
              ))}
            </div>
            <input className={input} placeholder={pt ? "Título curto" : "Short title"} value={title} onChange={(e) => setTitle(e.target.value)} />
            <textarea
              className={`${input} min-h-24`}
              placeholder={kind === "bug" ? (pt ? "O que aconteceu? O que você esperava?" : "What happened? What did you expect?") : pt ? "Descreva a ideia" : "Describe the idea"}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
            {kind === "bug" && (
              <textarea
                className={`${input} min-h-20`}
                placeholder={pt ? "Passos para acontecer de novo (1., 2., 3.…)" : "Steps to reproduce (1., 2., 3.…)"}
                value={steps}
                onChange={(e) => setSteps(e.target.value)}
              />
            )}
            <label className="flex cursor-pointer items-center gap-2 text-xs text-[#C5CBE0]">
              <input type="checkbox" checked={includeDiag} onChange={(e) => setIncludeDiag(e.target.checked)} className="h-4 w-4 accent-[#FF2E63]" />
              {pt ? "Incluir diagnóstico (versão, Windows, log recente — sem dados pessoais)" : "Include diagnostics (version, Windows, recent log — no personal data)"}
              <button type="button" onClick={() => setShowDiag((v) => !v)} className="ml-auto text-[#7DD3FC] hover:underline">
                {showDiag ? (pt ? "ocultar" : "hide") : pt ? "ver" : "view"}
              </button>
            </label>
            {showDiag && (
              <pre className="max-h-40 overflow-auto rounded-xl bg-black/40 p-3 text-[11px] whitespace-pre-wrap text-[#9DA6C2]">{diag || "…"}</pre>
            )}
            <div className="flex justify-end">
              <button type="button" disabled={sending} onClick={() => void submit()} className="anime-btn-crimson h-10 px-5 text-xs disabled:opacity-60">
                <Send className="h-4 w-4" />
                <span>{pt ? "Abrir no GitHub" : "Open on GitHub"}</span>
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
