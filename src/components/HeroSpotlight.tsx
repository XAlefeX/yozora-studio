import { useEffect, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import {
  CalendarClock,
  ChevronLeft,
  ChevronRight,
  Download,
  FolderDown,
  Play,
  Star,
} from "lucide-react";
import {
  localizeGenre,
  localizeSeasonLabel,
  localizeStatus,
  uiCopy,
  type AppLanguage,
} from "../lib/i18n";
import type { CatalogMediaItem } from "../types/anime";

interface HeroSpotlightProps {
  lang: AppLanguage;
  items: CatalogMediaItem[];
  onSelectAnime: (item: CatalogMediaItem) => void;
  onDownloadFullAnime: (item: CatalogMediaItem) => void;
  onOpenExternal: (url: string) => void;
}

export function HeroSpotlight({
  lang,
  items,
  onSelectAnime,
  onDownloadFullAnime,
  onOpenExternal,
}: HeroSpotlightProps) {
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const t = uiCopy(lang);

  useEffect(() => {
    setIndex(0);
  }, [items.length]);

  useEffect(() => {
    if (items.length <= 1 || paused) return;
    const timer = window.setInterval(() => {
      setIndex((prev) => (prev + 1) % items.length);
    }, 7000);
    return () => window.clearInterval(timer);
  }, [items.length, paused]);

  if (items.length === 0) return null;

  const active = items[index % items.length];
  const heroBg = active.bannerUrl || active.coverUrl;
  const primaryTitle =
    lang === "en" && active.titleEnglish
      ? active.titleEnglish
      : active.displayTitle;
  const secondaryTitle =
    lang === "en"
      ? active.titleRomaji !== primaryTitle
        ? active.titleRomaji
        : null
      : active.titleEnglish &&
          active.titleEnglish.toLowerCase() !== primaryTitle.toLowerCase()
        ? active.titleEnglish
        : null;

  return (
    <section
      aria-label={t.featuredBadge}
      data-dark-surface="true"
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      className="yozora-stage relative overflow-hidden rounded-2xl"
    >
      <AnimatePresence mode="sync">
        <motion.div
          key={active.anilistId + "-scene"}
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.45, ease: "easeOut" }}
          className="pointer-events-none absolute inset-0"
        >
          <img
            src={heroBg}
            alt=""
            aria-hidden="true"
            className="h-full w-full object-cover object-center opacity-72 saturate-[1.18]"
          />
          <div
            className="absolute inset-0"
            style={{
              background:
                "linear-gradient(90deg, rgba(7, 10, 20, 0.92) 0%, rgba(7, 10, 20, 0.74) 48%, rgba(7, 10, 20, 0.28) 100%)",
            }}
          />
          <div className="absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#070A14]/90 to-transparent" />
        </motion.div>
      </AnimatePresence>

      <div className="relative z-10 flex flex-col justify-between gap-5 p-5 sm:p-7 lg:flex-row lg:items-center">
        <AnimatePresence mode="wait">
          <motion.div
            key={active.anilistId + "-info-" + lang}
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -8 }}
            transition={{ type: "spring", bounce: 0, duration: 0.36 }}
            className="max-w-2xl flex-1 space-y-2.5"
          >
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <span className="anime-tab-chip inline-flex items-center gap-1.5 bg-[#FF2E63] px-2.5 py-1 font-semibold text-white">
                <span className="font-jp text-[11px]">注目</span>
                <span>{t.featuredBadge}</span>
              </span>

              {active.score && (
                <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#090D1A]/92 px-2.5 py-1 font-mono font-semibold text-[#F8F9FC]">
                  <Star className="h-3.5 w-3.5 fill-[#FBBF24] text-[#FBBF24]" />
                  {active.score}
                </span>
              )}

              <span
                className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 font-medium backdrop-blur-md ${
                  active.rawStatus === "NOT_YET_RELEASED"
                    ? "bg-[#F59E0B] font-bold text-[#090B12]"
                    : "border border-white/15 bg-[#090D1A]/75 text-[#E2E6F3]"
                }`}
              >
                {active.rawStatus === "NOT_YET_RELEASED" && (
                  <CalendarClock className="h-3.5 w-3.5" />
                )}
                {active.rawStatus === "NOT_YET_RELEASED"
                  ? t.notReleasedBadge
                  : localizeStatus(active.statusPt, lang)}
              </span>

              {active.seasonLabelPt && (
                <span className="rounded-md border border-white/12 bg-[#090D1A]/70 px-2.5 py-1 text-[#C5CBE0] backdrop-blur-md">
                  {localizeSeasonLabel(active.seasonLabelPt, lang)}
                </span>
              )}

              {active.studio && (
                <span className="rounded-md border border-white/12 bg-[#090D1A]/70 px-2.5 py-1 text-[#C5CBE0] backdrop-blur-md">
                  {active.studio}
                </span>
              )}
            </div>

            <div>
              {active.titleNative && (
                <div className="line-clamp-1 font-jp text-xs font-medium text-[#FF6B8B] sm:text-sm">
                  {active.titleNative}
                </div>
              )}
              <h1
                title={primaryTitle}
                className="mt-0.5 line-clamp-2 font-display text-2xl font-extrabold tracking-tight text-white sm:text-3xl"
              >
                {primaryTitle}
              </h1>
              {secondaryTitle && (
                <p className="mt-0.5 line-clamp-1 text-xs font-medium text-[#C5CBE0] sm:text-sm">
                  {secondaryTitle}
                </p>
              )}
            </div>

            {active.genresPt.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {active.genresPt.slice(0, 5).map((g) => (
                  <span
                    key={g}
                    className="rounded-md border border-white/12 bg-white/[0.07] px-2 py-0.5 text-[11.5px] font-medium text-[#E8ECF8]"
                  >
                    {localizeGenre(g, lang)}
                  </span>
                ))}
              </div>
            )}

            {active.synopsis && (
              <p className="line-clamp-2 max-w-xl text-sm leading-relaxed text-[#D5DCF0]">
                {active.synopsis}
              </p>
            )}

            <div className="flex flex-wrap items-center gap-3 pt-1.5">
              <button
                type="button"
                onClick={() => onSelectAnime(active)}
                className="anime-btn-crimson h-11 px-5 text-sm"
              >
                <Download className="h-4 w-4" strokeWidth={2.1} />
                <span>{t.episodesAndDownloads}</span>
              </button>

              <button
                type="button"
                onClick={() => onDownloadFullAnime(active)}
                className="anime-btn-ivory h-11 px-5 text-sm"
              >
                <FolderDown className="h-4 w-4" strokeWidth={2.1} />
                <span>{t.downloadSeason}</span>
              </button>

              {active.trailerUrl && (
                <button
                  type="button"
                  onClick={() => onOpenExternal(active.trailerUrl!)}
                  className="anime-btn-ghost h-11 px-4 text-sm"
                >
                  <Play className="h-4 w-4 fill-current" />
                  <span>{t.watchTrailer}</span>
                </button>
              )}
            </div>
          </motion.div>
        </AnimatePresence>

        <AnimatePresence mode="wait">
          <motion.button
            key={active.anilistId + "-poster"}
            type="button"
            onClick={() => onSelectAnime(active)}
            initial={{ opacity: 0, scale: 0.95 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.96 }}
            transition={{ type: "spring", bounce: 0, duration: 0.36 }}
            className="group hidden shrink-0 cursor-pointer lg:block"
          >
            <div className="anime-poster-frame h-64 w-44 overflow-hidden bg-[#101526] ring-1 ring-white/25 shadow-2xl">
              <img
                src={active.coverUrl}
                alt={primaryTitle}
                className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
              />
              <div className="anime-poster-sheen" />
            </div>
          </motion.button>
        </AnimatePresence>
      </div>

      {items.length > 1 && (
        <div className="relative z-10 flex items-center justify-between border-t border-white/[0.1] bg-[#070A14]/65 px-6 py-2.5 sm:px-8">
          <div className="flex items-center gap-1.5">
            {items.map((slide, i) => {
              const selected = i === index % items.length;
              return (
                <button
                  key={slide.anilistId}
                  type="button"
                  aria-label={slide.displayTitle}
                  onClick={() => setIndex(i)}
                  className={`h-2 cursor-pointer rounded-full transition-[transform,background-color] duration-200 ${
                    selected
                      ? "w-8 bg-[#FF2E63]"
                      : "w-2.5 bg-white/25 hover:bg-white/50"
                  }`}
                />
              );
            })}
          </div>

          <div className="flex items-center gap-1.5">
            <span className="mr-2 font-mono text-xs text-[#9DA6C2]">
              {(index % items.length) + 1} / {items.length}
            </span>
            <button
              type="button"
              aria-label={t.prevPage}
              onClick={() =>
                setIndex((prev) => (prev - 1 + items.length) % items.length)
              }
              className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#E2E6F3] hover:bg-white/[0.14]"
            >
              <ChevronLeft className="h-4 w-4" />
            </button>
            <button
              type="button"
              aria-label={t.nextPage}
              onClick={() => setIndex((prev) => (prev + 1) % items.length)}
              className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-white/15 bg-white/[0.06] text-[#E2E6F3] hover:bg-white/[0.14]"
            >
              <ChevronRight className="h-4 w-4" />
            </button>
          </div>
        </div>
      )}
    </section>
  );
}
