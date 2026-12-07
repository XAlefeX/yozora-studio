import { ChevronLeft, ChevronRight } from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";

export type PaginationAccent = "crimson" | "gold" | "emerald" | "sky";

interface PaginationBarProps {
  lang: AppLanguage;
  page: number;
  hasNextPage: boolean;
  loading?: boolean;
  maxPages?: number;
  accent: PaginationAccent;
  hintText?: string;
  onChangePage: (nextPage: number) => void;
}

const ACCENT_STYLES: Record<
  PaginationAccent,
  {
    border: string;
    label: string;
    activeBtn: string;
    hoverBorder: string;
  }
> = {
  crimson: {
    border: "border-[#FF2E63]/25",
    label: "text-[#FF8DA8]",
    activeBtn: "bg-[#FF2E63] text-white shadow-sm shadow-[#FF2E63]/35",
    hoverBorder: "hover:border-[#FF2E63]/60",
  },
  gold: {
    border: "border-[#F59E0B]/25",
    label: "text-[#FDE68A]",
    activeBtn: "bg-[#F59E0B] text-[#090B12] shadow-sm shadow-[#F59E0B]/30",
    hoverBorder: "hover:border-[#F59E0B]/60",
  },
  emerald: {
    border: "border-[#10B981]/25",
    label: "text-[#6EE7B7]",
    activeBtn: "bg-[#10B981] text-[#06120E] shadow-sm shadow-[#10B981]/30",
    hoverBorder: "hover:border-[#10B981]/60",
  },
  sky: {
    border: "border-[#38BDF8]/25",
    label: "text-[#7DD3FC]",
    activeBtn: "bg-[#38BDF8] text-[#060912] shadow-sm shadow-[#38BDF8]/30",
    hoverBorder: "hover:border-[#38BDF8]/60",
  },
};

export function PaginationBar({
  lang,
  page,
  hasNextPage,
  loading = false,
  maxPages = 50,
  accent,
  hintText,
  onChangePage,
}: PaginationBarProps) {
  if (page <= 1 && !hasNextPage) return null;
  const t = uiCopy(lang);
  const style = ACCENT_STYLES[accent];
  const pt = lang === "pt-BR";

  const maxVisible = hasNextPage
    ? Math.min(maxPages, Math.max(page + 3, 7))
    : page;
  const nums = new Set<number>([1]);
  for (
    let p = Math.max(1, page - 2);
    p <= Math.min(maxVisible, page + 2);
    p++
  ) {
    nums.add(p);
  }
  if (maxVisible > 1) nums.add(maxVisible);
  const sorted = Array.from(nums).sort((a, b) => a - b);
  const elems: Array<number | "ellipsis"> = [];
  for (let i = 0; i < sorted.length; i++) {
    if (i > 0 && sorted[i] - sorted[i - 1] > 1) {
      elems.push("ellipsis");
    }
    elems.push(sorted[i]);
  }

  return (
    <nav
      aria-label={t.pageLabel(page)}
      className={`yozora-stage mt-6 flex flex-col items-center justify-between gap-3 rounded-2xl border ${style.border} px-5 py-4 sm:flex-row`}
    >
      <div className="text-xs text-[#9DA6C2]">
        <span className={`font-semibold ${style.label}`}>
          {t.pageLabel(page)}
        </span>{" "}
        ·{" "}
        {hintText ??
          (pt
            ? "Navegue pelas páginas para explorar mais títulos"
            : "Browse pages to explore more titles")}
      </div>

      <div className="flex flex-wrap items-center justify-center gap-1.5">
        <button
          type="button"
          disabled={page <= 1 || loading}
          onClick={() => onChangePage(Math.max(1, page - 1))}
          className="inline-flex h-9 cursor-pointer items-center gap-1 rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-semibold text-[#E2E6F3] transition-colors hover:bg-white/[0.14] hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
        >
          <ChevronLeft className="h-3.5 w-3.5" />
          <span>{t.prevPage}</span>
        </button>

        {elems.map((el, idx) =>
          el === "ellipsis" ? (
            <span
              key={`dots-${idx}`}
              className="px-1.5 font-mono text-xs text-[#858EA8]"
            >
              ...
            </span>
          ) : (
            <button
              key={el}
              type="button"
              disabled={loading}
              onClick={() => onChangePage(el)}
              className={`h-9 min-w-[36px] cursor-pointer rounded-lg px-2.5 font-mono text-xs font-bold transition-colors ${
                el === page
                  ? style.activeBtn
                  : `border border-white/12 bg-white/[0.05] text-[#D5DCF0] ${style.hoverBorder} hover:text-white`
              }`}
            >
              {el}
            </button>
          ),
        )}

        <button
          type="button"
          disabled={!hasNextPage || page >= maxPages || loading}
          onClick={() => onChangePage(page + 1)}
          className="inline-flex h-9 cursor-pointer items-center gap-1 rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-semibold text-[#E2E6F3] transition-colors hover:bg-white/[0.14] hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
        >
          <span>{t.nextPage}</span>
          <ChevronRight className="h-3.5 w-3.5" />
        </button>
      </div>
    </nav>
  );
}
