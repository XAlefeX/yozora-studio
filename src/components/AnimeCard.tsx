import { memo, useState } from "react";
import { CalendarClock, Download, Film, Star } from "lucide-react";
import {
  localizeFormat,
  localizeGenre,
  localizeStatus,
  localizeWeekday,
  uiCopy,
  type AppLanguage,
} from "../lib/i18n";
import type { CatalogMediaItem } from "../types/anime";
import { LivingCover } from "./LivingCover";

interface AnimeCardProps {
  anime: CatalogMediaItem;
  lang?: AppLanguage;
  livingCovers?: boolean;
  onSelect: (anime: CatalogMediaItem) => void;
  onHover?: (anime: CatalogMediaItem) => void;
  index?: number;
}

export const AnimeCard = memo(function AnimeCard({
  anime,
  lang = "pt-BR",
  livingCovers = false,
  onSelect,
  onHover,
  index = 0,
}: AnimeCardProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const t = uiCopy(lang);

  const isUnreleased = anime.rawStatus === "NOT_YET_RELEASED";
  const dayLabel = localizeWeekday(anime.weekdayPt, lang);
  const episodePill = isUnreleased
    ? t.notReleasedBadge
    : anime.nextEpisode
      ? `EP ${anime.nextEpisode}${dayLabel ? ` · ${dayLabel.split("-")[0].slice(0, 3)}` : ""}`
      : anime.totalEpisodes
        ? `${anime.totalEpisodes} ${t.episodesShort}`
        : localizeFormat(anime.formatPt, lang);

  const cardTitle =
    lang === "en" && anime.titleEnglish
      ? anime.titleEnglish
      : anime.displayTitle;

  return (
    <button
      type="button"
      onClick={() => onSelect(anime)}
      onMouseEnter={() => onHover?.(anime)}
      className="group flex w-full cursor-pointer flex-col text-left active:scale-[0.98]"
    >
      <div className="anime-poster-frame aspect-[2/3] w-full overflow-hidden bg-[#101526] ring-1 ring-white/[0.14] group-hover:ring-[#FF2E63]/70">
        {anime.coverUrl && !imgFailed ? (
          <LivingCover
            src={anime.coverUrl}
            alt={cardTitle}
            enabled={livingCovers}
            genres={anime.genresPt}
            seedKey={`anime-${anime.anilistId}`}
            loading={index < 18 ? "eager" : "lazy"}
            onError={() => setImgFailed(true)}
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-[#101526] p-4 text-center text-[#858EA8]">
            <Film className="h-7 w-7 opacity-60" strokeWidth={1.5} />
            <span className="line-clamp-3 text-xs font-medium text-[#C5CBE0]">
              {cardTitle}
            </span>
          </div>
        )}

        <div className="anime-poster-sheen" />

        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-[#060811]/95 via-[#060811]/50 to-transparent" />

        <div className="absolute inset-x-2.5 top-2.5 flex items-start justify-between gap-1.5">
          {anime.score ? (
            <span className="inline-flex items-center gap-1 rounded-md border border-white/15 bg-[#070A14]/92 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-[#F8F9FC]">
              <Star className="h-2.5 w-2.5 fill-[#FBBF24] text-[#FBBF24]" />
              {anime.score}
            </span>
          ) : (
            <span />
          )}

          <span
            className={`inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[10.5px] font-semibold ${
              isUnreleased
                ? "bg-[#F59E0B] font-bold text-[#090B12]"
                : anime.rawStatus === "RELEASING"
                  ? "bg-[#FF2E63]/95 text-white"
                  : "border border-white/15 bg-[#070A14]/90 text-[#D5DCF0]"
            }`}
          >
            {isUnreleased && <CalendarClock className="h-2.5 w-2.5" />}
            {isUnreleased
              ? t.notReleasedShort
              : localizeStatus(anime.statusPt, lang)}
          </span>
        </div>

        <div className="absolute inset-x-2.5 bottom-2.5 flex items-center justify-between gap-1.5">
          <span className="truncate rounded-md border border-white/12 bg-[#070A14]/92 px-2 py-0.5 font-mono text-[10.5px] font-medium text-[#F8F9FC]">
            {episodePill}
          </span>

          <span
            className={`inline-flex shrink-0 items-center gap-1 rounded-md px-2 py-0.5 text-[10.5px] font-semibold opacity-0 transition-opacity duration-150 group-hover:opacity-100 ${
              isUnreleased
                ? "bg-[#F59E0B] font-bold text-[#090B12]"
                : "bg-[#FF2E63] text-white"
            }`}
          >
            {isUnreleased ? (
              <>
                <CalendarClock className="h-3 w-3" strokeWidth={2.2} />
                <span>{t.notReleasedShort}</span>
              </>
            ) : (
              <>
                <Download className="h-3 w-3" strokeWidth={2.2} />
                <span>{t.downloadCardAction}</span>
              </>
            )}
          </span>
        </div>
      </div>

      <div className="mt-2.5 px-0.5">
        {anime.titleNative && (
          <div className="truncate font-jp text-[10.5px] text-[#9DA6C2]">
            {anime.titleNative}
          </div>
        )}
        <h3 className="line-clamp-2 font-display text-[14px] font-semibold leading-snug text-[#F8F9FC] transition-colors group-hover:text-[#FF6B8B]">
          {cardTitle}
        </h3>
        <div className="mt-0.5 flex items-center gap-1.5 truncate text-[11.5px] text-[#9DA6C2]">
          <span>{anime.studio || localizeFormat(anime.formatPt, lang)}</span>
          {anime.genresPt[0] && (
            <>
              <span>/</span>
              <span className="truncate">
                {localizeGenre(anime.genresPt[0], lang)}
              </span>
            </>
          )}
        </div>
      </div>
    </button>
  );
});

export function AnimeCardSkeleton() {
  return (
    <div className="flex flex-col">
      <div className="anime-poster-frame aspect-[2/3] w-full animate-pulse bg-[#12182B]/80 ring-1 ring-white/[0.08]" />
      <div className="mt-2.5 h-3.5 w-4/5 animate-pulse rounded bg-white/10" />
      <div className="mt-1.5 h-3 w-1/2 animate-pulse rounded bg-white/[0.06]" />
    </div>
  );
}
