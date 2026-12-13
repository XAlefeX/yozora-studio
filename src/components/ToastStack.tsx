import { useRef } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import { useOverVideo } from "../lib/overVideo";

export interface ToastItem {
  id: string;
  title: string;
  description?: string;
  tone: "info" | "success" | "error";
}

interface ToastStackProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
  /** Player aberto: os toasts sobem para o topo e viram recorte sobre o vídeo. */
  overVideo?: boolean;
}

export function ToastStack({ toasts, onDismiss, overVideo = false }: ToastStackProps) {
  const ref = useRef<HTMLDivElement>(null);
  useOverVideo(ref, overVideo && toasts.length > 0);
  return (
    <div
      ref={ref}
      aria-live="polite"
      className={`pointer-events-none fixed right-5 flex w-88 max-w-[calc(100vw-2rem)] flex-col gap-2 ${
        overVideo ? "top-20 z-[200]" : "bottom-5 z-50"
      }`}
    >
      <AnimatePresence>
        {toasts.map((toast) => {
          const Icon =
            toast.tone === "success"
              ? CheckCircle2
              : toast.tone === "error"
                ? AlertCircle
                : Info;
          const iconColor =
            toast.tone === "success"
              ? "text-[#10B981]"
              : toast.tone === "error"
                ? "text-[#F43F5E]"
                : "text-[#A1A6B8]";

          return (
            <motion.div
              key={toast.id}
              initial={{ opacity: 0, y: 12, scale: 0.97 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: 8, scale: 0.97 }}
              transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
              className="pointer-events-auto flex items-start gap-3 rounded-xl border border-white/[0.12] bg-[#161922]/95 px-3.5 py-3 shadow-2xl backdrop-blur-md"
            >
              <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${iconColor}`} strokeWidth={1.75} />
              <div className="min-w-0 flex-1">
                <div className="text-xs font-semibold text-[#F4F4F7]">
                  {toast.title}
                </div>
                {toast.description && (
                  <p className="mt-0.5 text-xs leading-snug text-[#A1A6B8]">
                    {toast.description}
                  </p>
                )}
              </div>
              <button
                type="button"
                aria-label="Fechar notificação"
                onClick={() => onDismiss(toast.id)}
                className="flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-[#6E7489] hover:bg-white/[0.06] hover:text-white"
              >
                <X className="h-3.5 w-3.5" strokeWidth={1.75} />
              </button>
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
