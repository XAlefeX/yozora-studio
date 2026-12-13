import { useCallback, useEffect, useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertTriangle } from "lucide-react";

export interface ConfirmRequest {
  title: string;
  message: ReactNode;
  confirmLabel: string;
  cancelLabel?: string;
  /** Vermelho + ícone de alerta (ações que apagam algo). */
  danger?: boolean;
}

export interface ConfirmDialogProps extends ConfirmRequest {
  open: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Modal de confirmação. Esc cancela; o botão de confirmar recebe o foco. */
export function ConfirmDialog({
  open,
  title,
  message,
  confirmLabel,
  cancelLabel = "Cancelar",
  danger = false,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCancel();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onCancel]);

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          role="presentation"
          className="fixed inset-0 z-[300] flex items-center justify-center bg-black/65 p-4 backdrop-blur-sm"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          onClick={onCancel}
        >
          <motion.div
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="yozora-confirm-title"
            className="yozora-stage w-full max-w-md space-y-5 rounded-2xl border border-white/15 p-6"
            initial={{ scale: 0.96, y: 8 }}
            animate={{ scale: 1, y: 0 }}
            exit={{ scale: 0.96, y: 8 }}
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-3">
              <div
                className={`flex h-10 w-10 shrink-0 items-center justify-center rounded-xl ${
                  danger ? "bg-[#FF2E63]/20 text-[#FF6B8B]" : "bg-white/10 text-white"
                }`}
              >
                <AlertTriangle className="h-5 w-5" />
              </div>
              <div className="min-w-0 space-y-1.5">
                <h2 id="yozora-confirm-title" className="font-display text-base font-bold text-white">
                  {title}
                </h2>
                <div className="text-sm break-words text-[#C5CBE0]">{message}</div>
              </div>
            </div>
            <div className="flex justify-end gap-2">
              <button type="button" onClick={onCancel} className="anime-btn-ghost h-9 px-4 text-xs">
                {cancelLabel}
              </button>
              <button
                type="button"
                autoFocus
                onClick={onConfirm}
                className={`${danger ? "anime-btn-crimson" : "anime-btn-ghost"} h-9 px-4 text-xs`}
              >
                {confirmLabel}
              </button>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/**
 * Confirmação em uma linha: `if (await ask({...})) apagar()`.
 * Renderize `dialog` uma vez no componente.
 */
export function useConfirm() {
  const [pending, setPending] = useState<(ConfirmRequest & { resolve: (ok: boolean) => void }) | null>(null);
  const ask = useCallback(
    (req: ConfirmRequest) => new Promise<boolean>((resolve) => setPending({ ...req, resolve })),
    [],
  );
  const close = useCallback(
    (ok: boolean) =>
      setPending((cur) => {
        cur?.resolve(ok);
        return null;
      }),
    [],
  );
  const dialog = (
    <ConfirmDialog
      open={pending !== null}
      title={pending?.title ?? ""}
      message={pending?.message ?? ""}
      confirmLabel={pending?.confirmLabel ?? "OK"}
      cancelLabel={pending?.cancelLabel}
      danger={pending?.danger}
      onConfirm={() => close(true)}
      onCancel={() => close(false)}
    />
  );
  return { ask, dialog };
}
