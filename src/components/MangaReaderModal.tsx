import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { fitFontSize } from "../lib/fitText";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  ChevronLeft,
  ChevronRight,
  Columns2,
  Download,
  Eye,
  EyeOff,
  Languages,
  Loader2,
  Maximize2,
  Rows3,
  Settings2,
  Sparkles,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { api, formatBytes } from "../lib/tauri";
import type {
  LibraryEntry,
  LibrarySettings,
  MangaChapterItem,
  MangaChapterPage,
  MangaMediaItem,
  MangaPageTranslationResult,
  TranslatedSpeechBubble,
  UpsertEntryInput,
} from "../types/anime";

type ReaderMode = "vertical" | "horizontal_ltr" | "horizontal_rtl";
type HorizontalFitMode = "auto" | "height" | "width";

interface MangaReaderModalProps {
  lang: AppLanguage;
  open: boolean;
  manga: MangaMediaItem | null;
  chapters: MangaChapterItem[];
  initialChapterIndex: number;
  entryInput: UpsertEntryInput | null;
  libraryEntry: LibraryEntry | null;
  librarySettings: LibrarySettings;
  onUpdateSettings: (next: LibrarySettings) => Promise<void>;
  onLibraryEntryUpdated: (entry: LibraryEntry) => void;
  onClose: () => void;
  onToast: (
    title: string,
    desc?: string,
    tone?: "info" | "success" | "error",
  ) => void;
}

export function MangaReaderModal({
  lang,
  open,
  manga,
  chapters,
  initialChapterIndex,
  entryInput,
  libraryEntry,
  librarySettings,
  onUpdateSettings,
  onLibraryEntryUpdated,
  onClose,
  onToast,
}: MangaReaderModalProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";

  const [chapterIdx, setChapterIdx] = useState(initialChapterIndex);
  const [pages, setPages] = useState<MangaChapterPage[]>([]);
  const [loadingPages, setLoadingPages] = useState(false);
  const [pagesError, setPagesError] = useState<string | null>(null);
  const [dataUrls, setDataUrls] = useState<Record<string, string>>({});
  const [failedUrls, setFailedUrls] = useState<Set<string>>(() => new Set());

  const [readerMode, setReaderMode] = useState<ReaderMode>(() => {
    const saved = localStorage.getItem("yozora_reader_mode");
    if (
      saved === "vertical" ||
      saved === "horizontal_ltr" ||
      saved === "horizontal_rtl"
    ) {
      return saved;
    }
    return "vertical";
  });
  const [zoomPct, setZoomPct] = useState<number>(82);
  const [currentPageIdx, setCurrentPageIdx] = useState(0);
  const [horizontalFitMode, setHorizontalFitMode] = useState<HorizontalFitMode>("auto");

  // AI Speech-Bubble OCR & Translation state
  const [autoTranslateScroll, setAutoTranslateScroll] = useState(
    librarySettings.ocrAutoTranslateScroll,
  );
  const [showTranslated, setShowTranslated] = useState(true);
  const [translations, setTranslations] = useState<
    Record<string, MangaPageTranslationResult>
  >({});
  const [translatingUrls, setTranslatingUrls] = useState<Set<string>>(
    () => new Set(),
  );
  const [showTranslatorSettings, setShowTranslatorSettings] = useState(false);
  const [providerDraft, setProviderDraft] = useState(
    librarySettings.translatorProvider || "builtin",
  );
  const [apiKeyDraft, setApiKeyDraft] = useState(
    librarySettings.translatorApiKey || "",
  );
  const [endpointDraft, setEndpointDraft] = useState(
    librarySettings.translatorEndpoint || "http://127.0.0.1:11434/v1/chat/completions",
  );
  const [modelDraft, setModelDraft] = useState(
    librarySettings.translatorModel || "",
  );
  const [savingTranslator, setSavingTranslator] = useState(false);
  const [downloadingCbz, setDownloadingCbz] = useState(false);

  const scrollRef = useRef<HTMLDivElement>(null);
  const autoMarkedRef = useRef<Set<string>>(new Set());
  const inFlightImgRef = useRef<Set<string>>(new Set());
  const inFlightOcrRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    setChapterIdx(initialChapterIndex);
  }, [initialChapterIndex, manga?.id]);

  useEffect(() => {
    setAutoTranslateScroll(librarySettings.ocrAutoTranslateScroll);
    setProviderDraft(librarySettings.translatorProvider || "builtin");
    setApiKeyDraft(librarySettings.translatorApiKey || "");
    setEndpointDraft(
      librarySettings.translatorEndpoint ||
        "http://127.0.0.1:11434/v1/chat/completions",
    );
    setModelDraft(librarySettings.translatorModel || "");
  }, [librarySettings]);

  const currentChapter = chapters[chapterIdx] ?? null;

  const isCurrentChapterRead = useMemo(() => {
    if (!currentChapter || !libraryEntry) return false;
    return libraryEntry.completedUnits.includes(currentChapter.unitKey);
  }, [currentChapter, libraryEntry]);

  // Chapters in mgeko/vyvy are newest-first (idx 0 = newest, idx length-1 = oldest)
  const hasPrevChapter = chapterIdx < chapters.length - 1;
  const hasNextChapter = chapterIdx > 0;

  const markChapterRead = useCallback(
    async (ch: MangaChapterItem, completed = true) => {
      if (!entryInput) return;
      try {
        const updated = await api.libraryToggleUnit({
          input: entryInput,
          unitId: ch.unitKey,
          unitNumber: ch.chapterNumber,
          unitLabel: ch.title,
          completed,
        });
        onLibraryEntryUpdated(updated);
      } catch {
        // non-blocking
      }
    },
    [entryInput, onLibraryEntryUpdated],
  );

  // Load page list when chapter changes
  useEffect(() => {
    if (!open || !currentChapter) return;
    let cancelled = false;
    setLoadingPages(true);
    setPagesError(null);
    setPages([]);
    setCurrentPageIdx(0);
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }

    void api
      .getMangaChapterPages(currentChapter.sourceId, currentChapter.url)
      .then((res) => {
        if (cancelled) return;
        setPages(res.pages);
        if (res.pages.length === 0) {
          setPagesError(
            pt
              ? "Nenhuma página retornada por esta fonte. Tente trocar de fonte nos detalhes do mangá."
              : "No pages returned by this source. Try switching sources in manga details.",
          );
        }
      })
      .catch((err) => {
        if (!cancelled) setPagesError(String(err));
      })
      .finally(() => {
        if (!cancelled) setLoadingPages(false);
      });

    return () => {
      cancelled = true;
    };
  }, [open, currentChapter, pt]);

  const ensurePageLoaded = useCallback(
    async (page: MangaChapterPage) => {
      if (dataUrls[page.imageUrl] || inFlightImgRef.current.has(page.imageUrl)) {
        return;
      }
      inFlightImgRef.current.add(page.imageUrl);
      try {
        const url = await api.getMangaPageDataUrl(page.imageUrl, page.referer);
        setDataUrls((prev) => ({ ...prev, [page.imageUrl]: url }));
      } catch {
        setFailedUrls((prev) => {
          const next = new Set(prev);
          next.add(page.imageUrl);
          return next;
        });
      } finally {
        inFlightImgRef.current.delete(page.imageUrl);
      }
    },
    [dataUrls],
  );

  // Load initial pages & prefetch neighbors smoothly
  useEffect(() => {
    if (!open || pages.length === 0) return;
    if (readerMode === "vertical") {
      // Load in smooth small waves so vertical scroll never stutters
      let active = true;
      void (async () => {
        for (let i = 0; i < pages.length; i += 3) {
          if (!active) break;
          await Promise.all(
            pages.slice(i, i + 3).map((pg) => ensurePageLoaded(pg)),
          );
        }
      })();
      return () => {
        active = false;
      };
    } else {
      const target = [
        pages[currentPageIdx],
        pages[currentPageIdx + 1],
        pages[currentPageIdx + 2],
        pages[currentPageIdx - 1],
      ].filter(Boolean) as MangaChapterPage[];
      for (const pg of target) {
        void ensurePageLoaded(pg);
      }
    }
  }, [open, pages, readerMode, currentPageIdx, ensurePageLoaded]);

  const translatePageRef = useRef<
    ((page: MangaChapterPage, pageIdxOverride?: number, prefetchAhead?: boolean) => Promise<void>) | null
  >(null);
  const translatePage = useCallback(
    async (page: MangaChapterPage, pageIdxOverride?: number, prefetchAhead = true) => {
      if (!manga) return;
      if (
        translations[page.imageUrl] ||
        inFlightOcrRef.current.has(page.imageUrl)
      ) {
        return;
      }
      const idx =
        pageIdxOverride !== undefined
          ? pageIdxOverride
          : pages.findIndex((p) => p.imageUrl === page.imageUrl);
      const prevImageUrl = idx > 0 ? (pages[idx - 1]?.imageUrl ?? null) : null;
      const nextImageUrl =
        idx >= 0 && idx + 1 < pages.length
          ? (pages[idx + 1]?.imageUrl ?? null)
          : null;

      inFlightOcrRef.current.add(page.imageUrl);
      setTranslatingUrls((prev) => {
        const next = new Set(prev);
        next.add(page.imageUrl);
        return next;
      });
      try {
        const res = await api.translateMangaPageBubbles({
          mangaTitle: manga.title,
          imageUrl: page.imageUrl,
          referer: page.referer,
          targetLang: "pt-BR",
          prevImageUrl,
          nextImageUrl,
        });
        setTranslations((prev) => ({ ...prev, [page.imageUrl]: res }));
        // Pré-tradução das próximas 2 páginas (uma de cada vez, sem encadear mais).
        if (prefetchAhead && idx >= 0) {
          void (async () => {
            for (const k of [1, 2]) {
              const ahead = pages[idx + k];
              if (ahead) await translatePageRef.current?.(ahead, idx + k, false);
            }
          })();
        }
      } catch (err) {
        onToast(
          pt ? "Falha no OCR / Tradutor IA" : "AI OCR / Translator error",
          String(err),
          "error",
        );
      } finally {
        inFlightOcrRef.current.delete(page.imageUrl);
        setTranslatingUrls((prev) => {
          const next = new Set(prev);
          next.delete(page.imageUrl);
          return next;
        });
      }
    },
    [manga, pages, translations, onToast, pt],
  );
  translatePageRef.current = translatePage;

  // Auto-translate visible page + next page in Horizontal mode when autoTranslateScroll is ON
  useEffect(() => {
    if (!open || !autoTranslateScroll || readerMode === "vertical") return;
    const cur = pages[currentPageIdx];
    const nxt = pages[currentPageIdx + 1];
    if (cur) void translatePage(cur, currentPageIdx);
    if (nxt) void translatePage(nxt, currentPageIdx + 1);
  }, [open, autoTranslateScroll, readerMode, pages, currentPageIdx, translatePage]);

  // Auto-save read chapter when user reaches last page in Horizontal mode
  useEffect(() => {
    if (
      !open ||
      !currentChapter ||
      !librarySettings.autoSaveProgress ||
      pages.length === 0
    ) {
      return;
    }
    if (
      readerMode !== "vertical" &&
      currentPageIdx >= pages.length - 1 &&
      !autoMarkedRef.current.has(currentChapter.id)
    ) {
      autoMarkedRef.current.add(currentChapter.id);
      void markChapterRead(currentChapter, true);
    }
  }, [
    open,
    currentChapter,
    librarySettings.autoSaveProgress,
    pages.length,
    readerMode,
    currentPageIdx,
    markChapterRead,
  ]);

  // Safe clamped index so switching chapters/modes never reads undefined
  const safePageIdx =
    pages.length > 0 ? Math.min(Math.max(currentPageIdx, 0), pages.length - 1) : 0;

  // Step forward/backward in Horizontal LTR or RTL with chapter boundary auto-advance!
  const goForwardPage = useCallback(() => {
    if (pages.length === 0) return;
    if (safePageIdx < pages.length - 1) {
      setCurrentPageIdx(safePageIdx + 1);
      if (scrollRef.current) scrollRef.current.scrollTop = 0;
    } else if (hasNextChapter) {
      if (currentChapter && librarySettings.autoSaveProgress) {
        void markChapterRead(currentChapter, true);
      }
      setChapterIdx((i) => Math.max(i - 1, 0));
    }
  }, [
    pages.length,
    safePageIdx,
    hasNextChapter,
    currentChapter,
    librarySettings.autoSaveProgress,
    markChapterRead,
  ]);

  const goBackwardPage = useCallback(() => {
    if (pages.length === 0) return;
    if (safePageIdx > 0) {
      setCurrentPageIdx(safePageIdx - 1);
      if (scrollRef.current) scrollRef.current.scrollTop = 0;
    } else if (hasPrevChapter) {
      setChapterIdx((i) => Math.min(i + 1, chapters.length - 1));
    }
  }, [pages.length, safePageIdx, hasPrevChapter, chapters.length]);

  // Keyboard shortcuts
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      if (e.key === "Escape") {
        if (showTranslatorSettings) setShowTranslatorSettings(false);
        else onClose();
      } else if (e.key === "t" || e.key === "T") {
        setShowTranslated((v) => !v);
      } else if (readerMode !== "vertical") {
        const goNext =
          readerMode === "horizontal_rtl"
            ? e.key === "ArrowLeft" || e.key === "a" || e.key === "A" || e.key === " "
            : e.key === "ArrowRight" || e.key === "d" || e.key === "D" || e.key === " ";
        const goPrev =
          readerMode === "horizontal_rtl"
            ? e.key === "ArrowRight" || e.key === "d" || e.key === "D"
            : e.key === "ArrowLeft" || e.key === "a" || e.key === "A";
        if (goNext) {
          e.preventDefault();
          goForwardPage();
        } else if (goPrev) {
          e.preventDefault();
          goBackwardPage();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, readerMode, onClose, showTranslatorSettings, goForwardPage, goBackwardPage]);

  const handleChangeMode = (next: ReaderMode) => {
    setReaderMode(next);
    localStorage.setItem("yozora_reader_mode", next);
  };

  const handleToggleAutoTranslate = async () => {
    const next = !autoTranslateScroll;
    setAutoTranslateScroll(next);
    setShowTranslated(true);
    await onUpdateSettings({
      ...librarySettings,
      ocrAutoTranslateScroll: next,
    });
  };

  const handleSaveTranslatorSettings = async () => {
    setSavingTranslator(true);
    try {
      await onUpdateSettings({
        ...librarySettings,
        translatorProvider: providerDraft,
        translatorApiKey: apiKeyDraft.trim() || null,
        translatorEndpoint: endpointDraft.trim() || null,
        translatorModel: modelDraft.trim() || null,
      });
      // Clear cached translations so pages re-translate with new provider
      setTranslations({});
      setShowTranslatorSettings(false);
      onToast(
        pt ? "Tradutor IA atualizado!" : "AI Translator updated!",
        providerDraft === "builtin"
          ? pt
            ? "Usando tradutor contextual PT-BR integrado (gratuito)"
            : "Using free built-in contextual PT-BR engine"
          : `${providerDraft.toUpperCase()} configurado`,
        "success",
      );
    } finally {
      setSavingTranslator(false);
    }
  };

  const handleDownloadCbz = async () => {
    if (!manga || !currentChapter) return;
    setDownloadingCbz(true);
    try {
      const res = await api.downloadMangaChapterCbz({
        mangaTitle: manga.title,
        chapterTitle: currentChapter.title,
        sourceId: currentChapter.sourceId,
        chapterUrl: currentChapter.url,
      });
      onToast(
        pt ? "CBZ salvo com sucesso!" : "CBZ saved!",
        `${res.fileName} (${res.pageCount} ${pt ? "págs" : "pgs"} · ${formatBytes(res.sizeBytes)})`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setDownloadingCbz(false);
    }
  };

  const handleVerticalScroll = () => {
    const el = scrollRef.current;
    if (!el || !currentChapter || !librarySettings.autoSaveProgress) return;
    const ratio = (el.scrollTop + el.clientHeight) / Math.max(el.scrollHeight, 1);
    if (ratio > 0.88 && !autoMarkedRef.current.has(currentChapter.id)) {
      autoMarkedRef.current.add(currentChapter.id);
      void markChapterRead(currentChapter, true);
    }
  };

  if (!open || !manga || !currentChapter) return null;

  return (
    <div
      data-dark-surface="true"
      className="fixed inset-0 z-[60] flex flex-col bg-[#05070E] text-white"
    >
      {/* Sticky Mihon-Style Reader Top Bar */}
      <header className="flex flex-wrap items-center justify-between gap-2 border-b border-white/12 bg-[#090D18]/95 px-3 py-2.5 backdrop-blur-md sm:px-5">
        <div className="flex min-w-0 items-center gap-2.5">
          <button
            type="button"
            onClick={onClose}
            className="flex h-9 w-9 shrink-0 cursor-pointer items-center justify-center rounded-xl border border-white/15 bg-white/[0.06] text-white hover:border-red-400"
          >
            <X className="h-4 w-4" />
          </button>

          <div className="min-w-0">
            <div className="truncate font-display text-sm font-bold text-white">
              {manga.title}
            </div>
            <div className="flex items-center gap-2 text-[11px] text-[#9DA6C2]">
              <select
                value={chapterIdx}
                onChange={(e) => setChapterIdx(Number(e.target.value))}
                className="max-w-[230px] cursor-pointer rounded border border-white/15 bg-[#0D1325] px-1.5 py-0.5 text-[11px] font-semibold text-[#6EE7B7]"
              >
                {chapters.map((ch, idx) => (
                  <option key={ch.id} value={idx}>
                    {ch.title}
                  </option>
                ))}
              </select>
              <span>· {currentChapter.sourceName}</span>
              {currentChapter.sourceId === "local_cbz" && (
                <span className="rounded bg-[#10B981]/20 px-1.5 py-0.5 font-mono text-[10px] font-bold text-[#6EE7B7]">
                  Offline CBZ
                </span>
              )}
              {pages.length > 0 && (
                <span className="font-mono text-[#E2E6F3]">
                  {readerMode === "vertical"
                    ? `${pages.length} ${pt ? "págs" : "pgs"}`
                    : `${currentPageIdx + 1}/${pages.length}`}
                </span>
              )}
            </div>
          </div>
        </div>

        {/* Reader Mode + AI Speech-Bubble Translator Controls */}
        <div className="flex flex-wrap items-center gap-1.5">
          {/* Vertical vs Horizontal LTR vs Horizontal RTL */}
          <div className="flex items-center rounded-xl border border-white/15 bg-[#0D1325] p-0.5">
            <button
              type="button"
              onClick={() => handleChangeMode("vertical")}
              title={t.mangaReaderVertical}
              className={`inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg px-2.5 text-[11px] font-bold ${
                readerMode === "vertical"
                  ? "bg-[#10B981] text-[#06120E]"
                  : "text-[#C5CBE0] hover:text-white"
              }`}
            >
              <Rows3 className="h-3.5 w-3.5" />
              <span className="hidden md:inline">Vertical</span>
            </button>
            <button
              type="button"
              onClick={() => handleChangeMode("horizontal_ltr")}
              title={t.mangaReaderHorizLtr}
              className={`inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg px-2.5 text-[11px] font-bold ${
                readerMode === "horizontal_ltr"
                  ? "bg-[#10B981] text-[#06120E]"
                  : "text-[#C5CBE0] hover:text-white"
              }`}
            >
              <Columns2 className="h-3.5 w-3.5" />
              <span className="hidden md:inline">LTR</span>
            </button>
            <button
              type="button"
              onClick={() => handleChangeMode("horizontal_rtl")}
              title={t.mangaReaderHorizRtl}
              className={`inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg px-2.5 text-[11px] font-bold ${
                readerMode === "horizontal_rtl"
                  ? "bg-[#10B981] text-[#06120E]"
                  : "text-[#C5CBE0] hover:text-white"
              }`}
            >
              <Columns2 className="h-3.5 w-3.5" />
              <span className="hidden md:inline">RTL</span>
            </button>
          </div>

          {/* Horizontal Fit Mode Toggle (only shown in LTR/RTL) */}
          {readerMode !== "vertical" && (
            <button
              type="button"
              onClick={() =>
                setHorizontalFitMode((m) =>
                  m === "auto" ? "height" : m === "height" ? "width" : "auto",
                )
              }
              title={
                pt
                  ? "Ajuste da página no modo horizontal (Auto / Tela / Largura)"
                  : "Horizontal page fit mode (Auto / Screen / Width)"
              }
              className="inline-flex h-9 cursor-pointer items-center gap-1 rounded-xl border border-white/15 bg-[#0D1325] px-2.5 text-[11px] font-bold text-[#C5CBE0] hover:border-[#10B981] hover:text-white"
            >
              <Maximize2 className="h-3.5 w-3.5 text-[#10B981]" />
              <span>
                {horizontalFitMode === "auto"
                  ? "Auto"
                  : horizontalFitMode === "height"
                    ? pt
                      ? "Tela"
                      : "Fit H"
                    : pt
                      ? "Largura"
                      : "Fit W"}
              </span>
            </button>
          )}

          {/* Zoom */}
          <div className="hidden items-center gap-0.5 rounded-xl border border-white/15 bg-[#0D1325] p-0.5 sm:flex">
            <button
              type="button"
              onClick={() => setZoomPct((z) => Math.max(45, z - 10))}
              className="flex h-8 w-7 cursor-pointer items-center justify-center rounded-lg text-[#C5CBE0] hover:text-white"
            >
              <ZoomOut className="h-3.5 w-3.5" />
            </button>
            <span className="px-1 font-mono text-[11px] text-[#E2E6F3]">
              {zoomPct}%
            </span>
            <button
              type="button"
              onClick={() => setZoomPct((z) => Math.min(100, z + 10))}
              className="flex h-8 w-7 cursor-pointer items-center justify-center rounded-lg text-[#C5CBE0] hover:text-white"
            >
              <ZoomIn className="h-3.5 w-3.5" />
            </button>
          </div>

          {/* Auto-Translate While Scrolling Toggle */}
          <button
            type="button"
            onClick={() => void handleToggleAutoTranslate()}
            className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl px-3 text-xs font-bold transition-colors ${
              autoTranslateScroll
                ? "bg-gradient-to-r from-[#38BDF8] to-[#818CF8] text-[#060912] shadow-lg shadow-[#38BDF8]/25"
                : "border border-[#38BDF8]/40 bg-[#38BDF8]/12 text-[#BAE6FD] hover:bg-[#38BDF8]/22"
            }`}
          >
            <Sparkles className="h-3.5 w-3.5" />
            <span>
              {autoTranslateScroll
                ? t.mangaAutoTranslateOn
                : t.mangaAutoTranslateOff}
            </span>
          </button>

          {/* Toggle Translated PT-BR vs Original EN */}
          <button
            type="button"
            onClick={() => setShowTranslated((v) => !v)}
            title={pt ? "Atalho: tecla T" : "Shortcut: T key"}
            className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border px-2.5 text-xs font-semibold ${
              showTranslated
                ? "border-[#10B981]/50 bg-[#10B981]/15 text-[#6EE7B7]"
                : "border-white/15 bg-white/[0.06] text-[#C5CBE0]"
            }`}
          >
            {showTranslated ? (
              <Eye className="h-3.5 w-3.5" />
            ) : (
              <EyeOff className="h-3.5 w-3.5" />
            )}
            <span className="hidden lg:inline">
              {showTranslated ? t.mangaShowTranslated : t.mangaShowOriginal}
            </span>
          </button>

          {/* Translator Engine Settings */}
          <button
            type="button"
            onClick={() => setShowTranslatorSettings((v) => !v)}
            title={pt ? "Configurar Motor IA de Tradução" : "Configure AI Translator"}
            className="flex h-9 w-9 cursor-pointer items-center justify-center rounded-xl border border-white/15 bg-[#0D1325] text-[#C5CBE0] hover:border-[#38BDF8] hover:text-white"
          >
            <Settings2 className="h-4 w-4" />
          </button>

          {/* Mark Chapter Read (Manual or Status Indicator) */}
          <button
            type="button"
            onClick={() => void markChapterRead(currentChapter, !isCurrentChapterRead)}
            className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border px-3 text-xs font-bold ${
              isCurrentChapterRead
                ? "border-[#10B981] bg-[#10B981]/20 text-[#6EE7B7]"
                : "border-white/15 bg-white/[0.06] text-white hover:border-[#10B981]"
            }`}
          >
            <Check className="h-3.5 w-3.5" />
            <span className="hidden xl:inline">
              {isCurrentChapterRead
                ? pt
                  ? "Lido"
                  : "Read"
                : pt
                  ? "Marcar Lido"
                  : "Mark Read"}
            </span>
          </button>

          {/* CBZ Download (hidden when already reading local offline CBZ) */}
          {currentChapter.sourceId !== "local_cbz" && (
            <button
              type="button"
              disabled={downloadingCbz}
              onClick={() => void handleDownloadCbz()}
              className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border border-[#F59E0B]/40 bg-[#F59E0B]/15 px-3 text-xs font-bold text-[#FDE68A] hover:bg-[#F59E0B]/25 disabled:opacity-50"
            >
              {downloadingCbz ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Download className="h-3.5 w-3.5" />
              )}
              <span>CBZ</span>
            </button>
          )}
        </div>
      </header>

      {/* AI Speech-Bubble Translator Settings Popover */}
      {showTranslatorSettings && (
        <div className="border-b border-[#38BDF8]/30 bg-[#0B1224] px-5 py-4">
          <div className="mx-auto flex max-w-4xl flex-wrap items-end gap-3">
            <div className="min-w-[200px] flex-1">
              <label className="mb-1 block text-[11px] font-bold uppercase tracking-wider text-[#9DA6C2]">
                {pt ? "Motor de Tradução Contextual dos Balões" : "Context Translation Engine"}
              </label>
              <select
                value={providerDraft}
                onChange={(e) => setProviderDraft(e.target.value)}
                className="h-9 w-full rounded-lg border border-white/15 bg-[#060912] px-3 text-xs text-white"
              >
                <option value="builtin">
                  {pt
                    ? "Integrado Contextual PT-BR (Grátis · Zero Config · OCR Neural ONNX)"
                    : "Built-in Contextual PT-BR (Free · Zero Config · Neural ONNX OCR)"}
                </option>
                <option value="gemini">
                  Google Gemini 2.0 Flash (API Key · Tradução Literária Máxima)
                </option>
                <option value="openai_compatible">
                  Ollama Local / OpenAI-Compatible Endpoint
                </option>
              </select>
            </div>

            {providerDraft !== "builtin" && (
              <>
                <div className="min-w-[200px] flex-1">
                  <label className="mb-1 block text-[11px] font-bold uppercase tracking-wider text-[#9DA6C2]">
                    API Key
                  </label>
                  <input
                    type="password"
                    value={apiKeyDraft}
                    onChange={(e) => setApiKeyDraft(e.target.value)}
                    placeholder="AIza... / sk-..."
                    className="h-9 w-full rounded-lg border border-white/15 bg-[#060912] px-3 text-xs text-white"
                  />
                </div>
                {providerDraft === "openai_compatible" && (
                  <div className="min-w-[220px] flex-1">
                    <label className="mb-1 block text-[11px] font-bold uppercase tracking-wider text-[#9DA6C2]">
                      Endpoint URL
                    </label>
                    <input
                      type="text"
                      value={endpointDraft}
                      onChange={(e) => setEndpointDraft(e.target.value)}
                      className="h-9 w-full rounded-lg border border-white/15 bg-[#060912] px-3 text-xs text-white"
                    />
                  </div>
                )}
                <div className="w-40">
                  <label className="mb-1 block text-[11px] font-bold uppercase tracking-wider text-[#9DA6C2]">
                    Model
                  </label>
                  <input
                    type="text"
                    value={modelDraft}
                    onChange={(e) => setModelDraft(e.target.value)}
                    placeholder={
                      providerDraft === "gemini"
                        ? "gemini-2.0-flash"
                        : "qwen2.5:7b"
                    }
                    className="h-9 w-full rounded-lg border border-white/15 bg-[#060912] px-3 text-xs text-white"
                  />
                </div>
              </>
            )}

            <button
              type="button"
              disabled={savingTranslator}
              onClick={() => void handleSaveTranslatorSettings()}
              className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-[#38BDF8] px-4 text-xs font-bold text-[#060912] hover:brightness-110"
            >
              {savingTranslator && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>{pt ? "Salvar Motor" : "Save Engine"}</span>
            </button>
          </div>
        </div>
      )}

      {/* Main Reader Viewport */}
      <div
        ref={scrollRef}
        onScroll={handleVerticalScroll}
        className="flex-1 overflow-y-auto bg-[#04060C]"
      >
        {loadingPages && (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-sm text-[#9DA6C2]">
            <Loader2 className="h-8 w-8 animate-spin text-[#10B981]" />
            <span>
              {pt
                ? `Carregando páginas de ${currentChapter.title}...`
                : `Loading pages for ${currentChapter.title}...`}
            </span>
          </div>
        )}

        {pagesError && !loadingPages && (
          <div className="mx-auto mt-16 max-w-lg rounded-2xl border border-red-500/35 bg-red-500/10 p-6 text-center text-sm text-red-200">
            {pagesError}
          </div>
        )}

        {/* VERTICAL LONG-STRIP MODE */}
        {!loadingPages && pages.length > 0 && readerMode === "vertical" && (
          <div
            className="mx-auto flex flex-col items-center py-4"
            style={{ width: `${zoomPct}%`, maxWidth: "1240px" }}
          >
            {pages.map((pg, idx) => (
              <MangaTranslatedPage
                key={pg.imageUrl}
                page={pg}
                lang={lang}
                dataUrl={dataUrls[pg.imageUrl]}
                failed={failedUrls.has(pg.imageUrl)}
                translation={translations[pg.imageUrl]}
                translating={translatingUrls.has(pg.imageUrl)}
                showTranslated={showTranslated}
                autoTranslateOnVisible={autoTranslateScroll}
                onRetryLoad={() => void ensurePageLoaded(pg)}
                onTranslate={() => {
                  void translatePage(pg, idx);
                  // Proactive background lookahead: pre-translate next page while reading this one!
                  const nextPg = pages[idx + 1];
                  if (autoTranslateScroll && nextPg && dataUrls[nextPg.imageUrl]) {
                    void translatePage(nextPg, idx + 1);
                  }
                }}
              />
            ))}

            {/* Chapter End Footer */}
            <div className="mt-8 mb-12 flex w-full max-w-2xl flex-wrap items-center justify-between gap-3 rounded-2xl border border-white/15 bg-[#0A0F1D] p-5">
              <button
                type="button"
                disabled={!hasPrevChapter}
                onClick={() => setChapterIdx((i) => i + 1)}
                className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl border border-white/15 bg-white/[0.06] px-4 text-xs font-bold text-white hover:border-[#10B981] disabled:opacity-35"
              >
                <ArrowLeft className="h-4 w-4" />
                <span>{pt ? "Capítulo Anterior" : "Previous Chapter"}</span>
              </button>

              <button
                type="button"
                onClick={() => void markChapterRead(currentChapter, true)}
                className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl border border-[#10B981]/40 bg-[#10B981]/15 px-4 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/25"
              >
                <Check className="h-4 w-4" />
                <span>
                  {isCurrentChapterRead
                    ? pt
                      ? "Capítulo Salvo como Lido"
                      : "Chapter Marked Read"
                    : pt
                      ? "Marcar Capítulo Lido"
                      : "Mark Chapter Read"}
                </span>
              </button>

              <button
                type="button"
                disabled={!hasNextChapter}
                onClick={() => {
                  if (librarySettings.autoSaveProgress) {
                    void markChapterRead(currentChapter, true);
                  }
                  setChapterIdx((i) => i - 1);
                }}
                className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl bg-[#10B981] px-4 text-xs font-bold text-[#06120E] hover:brightness-110 disabled:opacity-35"
              >
                <span>{pt ? "Próximo Capítulo" : "Next Chapter"}</span>
                <ArrowRight className="h-4 w-4" />
              </button>
            </div>
          </div>
        )}

        {/* HORIZONTAL PAGE-BY-PAGE MODE (LTR or RTL — Mihon-style tap zones + smart webtoon fit!) */}
        {!loadingPages && pages.length > 0 && readerMode !== "vertical" && (() => {
          const activePage = pages[safePageIdx];
          if (!activePage) return null;
          const isRtl = readerMode === "horizontal_rtl";
          const canClickLeft = isRtl
            ? safePageIdx < pages.length - 1 || hasNextChapter
            : safePageIdx > 0 || hasPrevChapter;
          const canClickRight = isRtl
            ? safePageIdx > 0 || hasPrevChapter
            : safePageIdx < pages.length - 1 || hasNextChapter;
          const handleLeftZone = () => (isRtl ? goForwardPage() : goBackwardPage());
          const handleRightZone = () => (isRtl ? goBackwardPage() : goForwardPage());

          return (
            <div className="relative flex min-h-full flex-col items-center justify-between px-2 pt-3 pb-20 sm:px-6">
              {/* Interactive Page Stage with Left/Right Click-to-Turn Zones */}
              <div className="relative flex w-full flex-1 items-center justify-center">
                {/* Left Tap / Click Navigation Zone */}
                <button
                  type="button"
                  aria-label={isRtl ? (pt ? "Próxima página" : "Next page") : (pt ? "Página anterior" : "Previous page")}
                  disabled={!canClickLeft}
                  onClick={handleLeftZone}
                  className="group/nav fixed top-16 bottom-16 left-0 z-20 flex w-[18%] min-w-[56px] max-w-[180px] cursor-pointer items-center justify-start pl-3 text-white/0 transition-colors hover:bg-gradient-to-r hover:from-black/45 hover:to-transparent hover:text-white/90 disabled:pointer-events-none"
                >
                  <span className="flex h-11 w-11 items-center justify-center rounded-full border border-white/15 bg-black/60 opacity-0 backdrop-blur-sm transition-opacity group-hover/nav:opacity-100">
                    <ChevronLeft className="h-6 w-6" />
                  </span>
                </button>

                {/* Page Container (clicks on left/right 35% of image also turn pages!) */}
                <div
                  className="relative flex justify-center"
                  style={{
                    width: horizontalFitMode === "width" ? `${zoomPct}%` : "auto",
                    maxWidth: "1180px",
                  }}
                  onClick={(e) => {
                    const rect = e.currentTarget.getBoundingClientRect();
                    const relX = (e.clientX - rect.left) / Math.max(rect.width, 1);
                    if (relX <= 0.34) {
                      handleLeftZone();
                    } else if (relX >= 0.66) {
                      handleRightZone();
                    }
                  }}
                >
                  <MangaTranslatedPage
                    key={`${activePage.imageUrl}-${readerMode}-${horizontalFitMode}`}
                    page={activePage}
                    lang={lang}
                    dataUrl={dataUrls[activePage.imageUrl]}
                    failed={failedUrls.has(activePage.imageUrl)}
                    translation={translations[activePage.imageUrl]}
                    translating={translatingUrls.has(activePage.imageUrl)}
                    showTranslated={showTranslated}
                    autoTranslateOnVisible={false}
                    horizontalFitMode={horizontalFitMode}
                    zoomPct={zoomPct}
                    onRetryLoad={() => void ensurePageLoaded(activePage)}
                    onTranslate={() => void translatePage(activePage, safePageIdx)}
                  />
                </div>

                {/* Right Tap / Click Navigation Zone */}
                <button
                  type="button"
                  aria-label={isRtl ? (pt ? "Página anterior" : "Previous page") : (pt ? "Próxima página" : "Next page")}
                  disabled={!canClickRight}
                  onClick={handleRightZone}
                  className="group/nav fixed top-16 bottom-16 right-0 z-20 flex w-[18%] min-w-[56px] max-w-[180px] cursor-pointer items-center justify-end pr-3 text-white/0 transition-colors hover:bg-gradient-to-l hover:from-black/45 hover:to-transparent hover:text-white/90 disabled:pointer-events-none"
                >
                  <span className="flex h-11 w-11 items-center justify-center rounded-full border border-white/15 bg-black/60 opacity-0 backdrop-blur-sm transition-opacity group-hover/nav:opacity-100">
                    <ChevronRight className="h-6 w-6" />
                  </span>
                </button>
              </div>

              {/* Sticky Bottom Page Stepper (always accessible, RTL-aware direction!) */}
              <div className="fixed bottom-3 left-1/2 z-30 flex -translate-x-1/2 flex-wrap items-center justify-center gap-2 rounded-2xl border border-white/15 bg-[#090E1C]/95 px-4 py-2 shadow-2xl backdrop-blur-md">
                <span className="hidden rounded-md bg-[#10B981]/15 px-2 py-0.5 font-mono text-[10px] font-bold text-[#6EE7B7] sm:inline">
                  {isRtl ? "← RTL" : "LTR →"}
                </span>

                <button
                  type="button"
                  disabled={!canClickLeft}
                  onClick={handleLeftZone}
                  className={`inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg px-3 text-xs font-bold disabled:opacity-35 ${
                    isRtl
                      ? "bg-[#10B981] text-[#06120E]"
                      : "border border-white/15 bg-white/[0.06] text-white"
                  }`}
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  <span>
                    {isRtl
                      ? safePageIdx >= pages.length - 1 && hasNextChapter
                        ? pt
                          ? "Próx Cap"
                          : "Next Ch"
                        : pt
                          ? "Próxima"
                          : "Next"
                      : safePageIdx <= 0 && hasPrevChapter
                        ? pt
                          ? "Cap Ant"
                          : "Prev Ch"
                        : pt
                          ? "Anterior"
                          : "Prev"}
                  </span>
                </button>

                <input
                  type="range"
                  dir={isRtl ? "rtl" : "ltr"}
                  min={0}
                  max={Math.max(pages.length - 1, 0)}
                  value={safePageIdx}
                  onChange={(e) => {
                    setCurrentPageIdx(Number(e.target.value));
                    if (scrollRef.current) scrollRef.current.scrollTop = 0;
                  }}
                  className="w-36 accent-[#10B981] sm:w-48"
                />
                <span className="min-w-[54px] text-center font-mono text-xs font-bold text-[#6EE7B7]">
                  {safePageIdx + 1} / {pages.length}
                </span>

                <button
                  type="button"
                  disabled={!canClickRight}
                  onClick={handleRightZone}
                  className={`inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg px-3 text-xs font-bold disabled:opacity-35 ${
                    isRtl
                      ? "border border-white/15 bg-white/[0.06] text-white"
                      : "bg-[#10B981] text-[#06120E]"
                  }`}
                >
                  <span>
                    {isRtl
                      ? safePageIdx <= 0 && hasPrevChapter
                        ? pt
                          ? "Cap Ant"
                          : "Prev Ch"
                        : pt
                          ? "Anterior"
                          : "Prev"
                      : safePageIdx >= pages.length - 1 && hasNextChapter
                        ? pt
                          ? "Próx Cap"
                          : "Next Ch"
                        : pt
                          ? "Próxima"
                          : "Next"}
                  </span>
                  <ArrowRight className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          );
        })()}
      </div>
    </div>
  );
}

const MangaTranslatedPage = memo(function MangaTranslatedPage({
  page,
  lang,
  dataUrl,
  failed,
  translation,
  translating,
  showTranslated,
  autoTranslateOnVisible,
  horizontalFitMode,
  zoomPct = 82,
  onRetryLoad,
  onTranslate,
}: {
  page: MangaChapterPage;
  lang: AppLanguage;
  dataUrl?: string;
  failed: boolean;
  translation?: MangaPageTranslationResult;
  translating: boolean;
  showTranslated: boolean;
  autoTranslateOnVisible: boolean;
  horizontalFitMode?: HorizontalFitMode;
  zoomPct?: number;
  onRetryLoad: () => void;
  onTranslate: () => void;
}) {
  const pt = lang === "pt-BR";
  const imgFrameRef = useRef<HTMLDivElement>(null);
  const [frameSize, setFrameSize] = useState({ width: 800, height: 1200 });
  const [naturalAspect, setNaturalAspect] = useState<number>(1.5);

  // Measure the EXACT rendered <img> box so speech-bubble patches & text align pixel-for-pixel
  // across Vertical, Horizontal LTR, Horizontal RTL, and any zoom level!
  useEffect(() => {
    const el = imgFrameRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const w = entry.contentRect.width;
        const h = entry.contentRect.height;
        if (w > 40 && h > 40) {
          setFrameSize({ width: w, height: h });
        }
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [dataUrl]);

  // Auto-translate when page approaches viewport in Vertical mode!
  useEffect(() => {
    if (!autoTranslateOnVisible || translation || translating || !dataUrl) return;
    const el = imgFrameRef.current;
    if (!el) return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          onTranslate();
          io.disconnect();
        }
      },
      { rootMargin: "550px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [autoTranslateOnVisible, translation, translating, dataUrl, onTranslate]);

  // In Horizontal mode: tall webtoon strips (>2.2 aspect) automatically fit-width so they never
  // collapse into an unreadable narrow strip, while classic manga pages fit cleanly to screen height!
  const isHorizontal = horizontalFitMode !== undefined;
  const effectiveFitHeight =
    isHorizontal &&
    (horizontalFitMode === "height" ||
      (horizontalFitMode === "auto" && naturalAspect <= 2.2));

  return (
    <div
      className={`group relative select-none bg-[#0A0D16] ${
        effectiveFitHeight ? "inline-flex justify-center" : "w-full"
      }`}
    >
      {/* Floating Per-Page AI Translate Pill */}
      <div
        className="absolute top-2.5 right-2.5 z-30 flex items-center gap-1.5 opacity-85 transition-opacity group-hover:opacity-100"
        onClick={(e) => e.stopPropagation()}
      >
        {translating ? (
          <span className="inline-flex items-center gap-1.5 rounded-lg border border-[#38BDF8]/40 bg-[#070B16]/92 px-2.5 py-1 text-[11px] font-bold text-[#7DD3FC] shadow-lg">
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
            <span>
              {pt ? "Lendo balões (IA)..." : "Reading bubbles (AI)..."}
            </span>
          </span>
        ) : translation ? (
          <span className="inline-flex items-center gap-1 rounded-lg border border-[#10B981]/40 bg-[#071510]/90 px-2.5 py-1 text-[10.5px] font-bold text-[#6EE7B7] shadow">
            <Languages className="h-3 w-3" />
            <span>
              {translation.bubbles.length}{" "}
              {pt ? "balões PT-BR" : "PT-BR bubbles"} · {translation.elapsedMs}ms
            </span>
          </span>
        ) : (
          <button
            type="button"
            onClick={onTranslate}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#38BDF8]/45 bg-[#070B16]/90 px-2.5 py-1 text-[11px] font-bold text-[#BAE6FD] shadow-lg hover:bg-[#38BDF8] hover:text-[#060912]"
          >
            <Languages className="h-3.5 w-3.5" />
            <span>
              {pt
                ? `Traduzir Pág. ${page.index + 1}`
                : `Translate Pg. ${page.index + 1}`}
            </span>
          </button>
        )}
      </div>

      {/* Exact Image Frame (Hugs <img> 1:1 so Lens overlays NEVER misalign!) */}
      {dataUrl ? (
        <div
          ref={imgFrameRef}
          className={`relative leading-none ${
            effectiveFitHeight ? "inline-block" : "w-full"
          }`}
        >
          <img
            src={dataUrl}
            alt={`Page ${page.index + 1}`}
            onLoad={(e) => {
              const im = e.currentTarget;
              if (im.naturalWidth > 0 && im.naturalHeight > 0) {
                setNaturalAspect(im.naturalHeight / im.naturalWidth);
              }
            }}
            style={
              effectiveFitHeight
                ? {
                    maxHeight: `${Math.round(Math.max(68, Math.min(92, zoomPct + 4)))}vh`,
                    maxWidth: "92vw",
                  }
                : undefined
            }
            className={
              effectiveFitHeight
                ? "block h-auto w-auto object-contain"
                : "block h-auto w-full"
            }
            draggable={false}
          />

          {/* Google Lens / Samsung Style Ink-Only Inpainting + Crisp PT-BR Typeset Overlay */}
          {showTranslated && translation && translation.bubbles.length > 0 && (
            <div className="pointer-events-none absolute inset-0 z-10 overflow-hidden">
              {translation.bubbles.map((b) => (
                <SpeechBubbleOverlayBox
                  key={b.id}
                  bubble={b}
                  containerWidth={frameSize.width}
                  containerHeight={frameSize.height}
                />
              ))}
            </div>
          )}
        </div>
      ) : failed ? (
        <div
          ref={imgFrameRef}
          className="flex h-64 w-full min-w-[320px] flex-col items-center justify-center gap-2 text-xs text-[#9DA6C2]"
        >
          <span>
            {pt
              ? `Erro ao carregar página ${page.index + 1}`
              : `Failed to load page ${page.index + 1}`}
          </span>
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onRetryLoad();
            }}
            className="cursor-pointer rounded-lg bg-white/10 px-3 py-1 font-semibold text-white hover:bg-white/20"
          >
            {pt ? "Tentar novamente" : "Retry"}
          </button>
        </div>
      ) : (
        <div
          ref={imgFrameRef}
          className="flex h-[520px] w-full min-w-[320px] items-center justify-center text-xs text-[#858EA8]"
        >
          <Loader2 className="mr-2 h-5 w-5 animate-spin text-[#10B981]" />
          <span>
            {pt ? `Carregando pág. ${page.index + 1}...` : `Loading pg. ${page.index + 1}...`}
          </span>
        </div>
      )}
    </div>
  );
});

function SpeechBubbleOverlayBox({
  bubble,
  containerWidth,
  containerHeight,
}: {
  bubble: TranslatedSpeechBubble;
  containerWidth: number;
  containerHeight: number;
}) {
  const hasLensPatch = Boolean(bubble.patchDataUrl);
  const translated = bubble.translatedText.trim();

  // Secondary seam half (bubble sliced between 2 webtoon images): erase leftover English tail
  // silently via transparent RGBA patch without duplicating translated PT-BR text!
  if (!translated) {
    if (!hasLensPatch || !bubble.patchDataUrl) return null;
    return (
      <div
        style={{
          left: `${bubble.x * 100}%`,
          top: `${bubble.y * 100}%`,
          width: `${bubble.width * 100}%`,
          height: `${bubble.height * 100}%`,
        }}
        className="pointer-events-none absolute"
      >
        <img
          src={bubble.patchDataUrl}
          alt=""
          draggable={false}
          className="pointer-events-none absolute inset-0 h-full w-full"
        />
      </div>
    );
  }

  const bg = bubble.bgHex || "#FFFFFF";
  const plate = Boolean(bubble.plate);
  const [tx, ty, tw, th] = bubble.textRect ?? [bubble.x, bubble.y, bubble.width, bubble.height];
  // Sem remendo e sem placa (remendo não deu certo): cobre com a cor do balão.
  const solidBox = !hasLensPatch && !plate;
  // Halo na cor do fundo deixa as letras nítidas por cima do balão.
  const textHalo = hasLensPatch
    ? `0 0 3px ${bg}, 1px 0 2px ${bg}, -1px 0 2px ${bg}, 0 1px 2px ${bg}, 0 -1px 2px ${bg}, 1px 1px 1px ${bg}, -1px -1px 1px ${bg}`
    : undefined;

  return (
    <>
      {/* Remendo: apaga o texto original na área inteira em que ele estava. */}
      {hasLensPatch && bubble.patchDataUrl && (
        <img
          src={bubble.patchDataUrl}
          alt=""
          draggable={false}
          style={{
            left: `${bubble.x * 100}%`,
            top: `${bubble.y * 100}%`,
            width: `${bubble.width * 100}%`,
            height: `${bubble.height * 100}%`,
          }}
          className="pointer-events-none absolute"
        />
      )}
      <FittedBubbleText
        text={translated}
        title={`EN: ${bubble.originalText}`}
        // Remonta quando o tamanho da página muda (zoom/janela) para medir de novo.
        key={`${containerWidth}x${containerHeight}`}
        style={{
          left: `${tx * 100}%`,
          top: `${ty * 100}%`,
          width: `${tw * 100}%`,
          height: `${th * 100}%`,
          backgroundColor: plate ? "rgba(16, 20, 32, 0.94)" : solidBox ? bg : "transparent",
          borderRadius: plate ? "8px" : solidBox ? "40%" : undefined,
          padding: plate ? "2px 6px" : undefined,
          color: plate ? "#F8FAFC" : bubble.textHex,
          lineHeight: 1.08,
        }}
        textShadow={textHalo}
      />
    </>
  );
}

/** Texto do balão com a maior fonte que cabe de verdade (ver lib/fitText.ts). */
function FittedBubbleText({
  text,
  title,
  style,
  textShadow,
}: {
  text: string;
  title: string;
  style: CSSProperties;
  textShadow?: string;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const textRef = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    if (boxRef.current && textRef.current) fitFontSize(boxRef.current, textRef.current);
  }, [text]);
  return (
    <div
      ref={boxRef}
      title={title}
      style={style}
      className="pointer-events-auto absolute flex items-center justify-center overflow-hidden text-center font-manga-bubble font-bold"
    >
      <span
        ref={textRef}
        lang="pt-BR"
        style={{ textShadow, hyphens: "auto", overflowWrap: "anywhere" }}
        className="relative z-10 block w-full px-0.5"
      >
        {text}
      </span>
    </div>
  );
}
