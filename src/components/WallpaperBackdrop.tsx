import { useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "framer-motion";
import type { StudioTheme, WallpaperRule } from "../lib/studioSettings";
import { toLocalFileUrl } from "../lib/tauri";
import type { WallpaperItem } from "../types/anime";

interface WallpaperBackdropProps {
  mode?: "anime" | "cinema";
  theme?: StudioTheme;
  rule?: WallpaperRule;
  opacityPct?: number;
  blurPx?: number;
  particlesEnabled?: boolean;
  wallpapers: WallpaperItem[];
  activeIndex: number;
  onChangeIndex: (next: number) => void;
  overrideImageUrl?: string | null;
  paused: boolean;
}

export const CURATED_ANIME_WALLPAPERS: WallpaperItem[] = [
  {
    id: "154587",
    title: "Sousou no Frieren",
    subtitle: "Frieren: Beyond Journey's End",
    imageUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/banner/154587-ivXNJ23SM1xB.jpg",
    coverUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx154587-gHSraOSa0nBG.jpg",
    malId: 52991,
    matchedSlug: null,
    score: "9.3",
  },
  {
    id: "151807",
    title: "Ore dake Level Up na Ken",
    subtitle: "Solo Leveling",
    imageUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/banner/151807-37yfQA3ym8PA.jpg",
    coverUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx151807-m1gX3iwfIsLu.png",
    malId: 52299,
    matchedSlug: null,
    score: "8.6",
  },
  {
    id: "171018",
    title: "Dandadan",
    subtitle: "DAN DA DAN",
    imageUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/banner/171018-20q1B6g2G2k8.jpg",
    coverUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx171018-2ldCj6QywuOa.jpg",
    malId: 57334,
    matchedSlug: null,
    score: "8.7",
  },
  {
    id: "101922",
    title: "Kimetsu no Yaiba",
    subtitle: "Demon Slayer",
    imageUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/banner/101922-YfZhKBUDDS6L.jpg",
    coverUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx101922-WBsBl0ClmgYL.jpg",
    malId: 38000,
    matchedSlug: null,
    score: "8.5",
  },
  {
    id: "161645",
    title: "Kusuriya no Hitorigoto",
    subtitle: "The Apothecary Diaries",
    imageUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/banner/161645-7I5c84f12b7W.jpg",
    coverUrl:
      "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx161645-S52R5G7m8H9Q.jpg",
    malId: 54492,
    matchedSlug: null,
    score: "8.9",
  },
];

// Lightweight normal HD cinema backdrops (~90 KB each, same fast footprint as anime banners)
export const CURATED_CINEMA_WALLPAPERS: WallpaperItem[] = [
  {
    id: "tt15239678",
    title: "Duna: Parte Dois",
    subtitle: "Dune: Part Two",
    imageUrl: "https://images.metahub.space/background/medium/tt15239678/img",
    coverUrl: "https://images.metahub.space/poster/small/tt15239678/img",
    malId: null,
    matchedSlug: "movie",
    score: "8.4",
  },
  {
    id: "tt0816692",
    title: "Interestelar",
    subtitle: "Interstellar",
    imageUrl: "https://images.metahub.space/background/medium/tt0816692/img",
    coverUrl: "https://images.metahub.space/poster/small/tt0816692/img",
    malId: null,
    matchedSlug: "movie",
    score: "8.7",
  },
  {
    id: "tt15398776",
    title: "Oppenheimer",
    subtitle: "Oppenheimer",
    imageUrl: "https://images.metahub.space/background/medium/tt15398776/img",
    coverUrl: "https://images.metahub.space/poster/small/tt15398776/img",
    malId: null,
    matchedSlug: "movie",
    score: "8.3",
  },
  {
    id: "tt1877830",
    title: "Batman",
    subtitle: "The Batman",
    imageUrl: "https://images.metahub.space/background/medium/tt1877830/img",
    coverUrl: "https://images.metahub.space/poster/small/tt1877830/img",
    malId: null,
    matchedSlug: "movie",
    score: "7.8",
  },
  {
    id: "tt0903747",
    title: "Breaking Bad",
    subtitle: "A Química do Mal",
    imageUrl: "https://images.metahub.space/background/medium/tt0903747/img",
    coverUrl: "https://images.metahub.space/poster/small/tt0903747/img",
    malId: null,
    matchedSlug: "series",
    score: "9.5",
  },
];

const SAKURA_PETALS = [
  { left: "11%", size: 8, duration: "21s", delay: "0s" },
  { left: "34%", size: 9, duration: "24s", delay: "3s" },
  { left: "61%", size: 7, duration: "20s", delay: "6s" },
  { left: "86%", size: 9, duration: "22s", delay: "1.5s" },
];

const CINEMA_EMBERS = [
  { left: "14%", size: 5, duration: "23s", delay: "0s" },
  { left: "42%", size: 5, duration: "21s", delay: "4s" },
  { left: "70%", size: 4, duration: "25s", delay: "2s" },
  { left: "90%", size: 5, duration: "22s", delay: "6s" },
];

export function WallpaperBackdrop({
  mode = "anime",
  theme = "dark",
  rule,
  opacityPct = 84,
  blurPx = 0,
  particlesEnabled = true,
  wallpapers,
  activeIndex,
  onChangeIndex,
  overrideImageUrl,
  paused,
}: WallpaperBackdropProps) {
  const isCinema = mode === "cinema";
  const isLight = theme === "light";
  const effectiveMode = rule?.mode ?? "auto";
  const customImages = useMemo(
    () => (rule?.images ?? []).map((p) => toLocalFileUrl(p)).filter(Boolean),
    [rule?.images],
  );
  const [customIdx, setCustomIdx] = useState(0);

  useEffect(() => {
    setCustomIdx(0);
  }, [effectiveMode, customImages.length]);

  const pool = useMemo(() => {
    const fallback = isCinema
      ? CURATED_CINEMA_WALLPAPERS
      : CURATED_ANIME_WALLPAPERS;
    const merged: WallpaperItem[] = [];
    const seen = new Set<string>();
    for (const item of [...wallpapers, ...fallback]) {
      if (!item.imageUrl || seen.has(item.imageUrl)) continue;
      seen.add(item.imageUrl);
      merged.push(item);
    }
    return merged;
  }, [wallpapers, isCinema]);

  const intervalMs = Math.max(4, rule?.intervalSec ?? 12) * 1000;

  useEffect(() => {
    if (paused || overrideImageUrl) return;
    if (effectiveMode === "slideshow" && customImages.length > 1) {
      const id = window.setInterval(() => {
        setCustomIdx((prev) => (prev + 1) % customImages.length);
      }, intervalMs);
      return () => window.clearInterval(id);
    }
    if (effectiveMode === "auto" && pool.length > 1) {
      const id = window.setInterval(() => {
        onChangeIndex((activeIndex + 1) % pool.length);
      }, intervalMs);
      return () => window.clearInterval(id);
    }
  }, [
    activeIndex,
    customImages.length,
    effectiveMode,
    intervalMs,
    onChangeIndex,
    overrideImageUrl,
    paused,
    pool.length,
  ]);

  const currentItem = pool.length > 0 ? pool[activeIndex % pool.length] : null;
  let activeUrl: string | null = null;
  if (effectiveMode === "solid") {
    activeUrl = null;
  } else if (effectiveMode === "single" && customImages.length > 0) {
    activeUrl = customImages[0];
  } else if (effectiveMode === "slideshow" && customImages.length > 0) {
    activeUrl = customImages[customIdx % customImages.length];
  } else {
    activeUrl = overrideImageUrl || currentItem?.imageUrl || null;
  }

  const normalizedOpacity = Math.max(0.15, Math.min(1, opacityPct / 100));

  return (
    <div
      aria-hidden="true"
      className={`pointer-events-none fixed inset-0 z-0 overflow-hidden ${
        isLight ? "bg-[#eef2f7]" : "bg-[#060811]"
      }`}
      style={{ transform: "translateZ(0)" }}
    >
      {/* Pure GPU opacity crossfade (no continuous full-screen scale thrash during scroll!) */}
      <AnimatePresence mode="sync">
        {activeUrl && (
          <motion.div
            key={activeUrl}
            initial={{ opacity: 0 }}
            animate={{
              opacity: isLight
                ? Math.min(normalizedOpacity, 0.55)
                : normalizedOpacity,
            }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.9, ease: "easeInOut" }}
            className="absolute inset-0 will-change-[opacity]"
          >
            <img
              src={activeUrl}
              alt=""
              decoding="async"
              style={
                blurPx > 0
                  ? { filter: `blur(${blurPx}px)`, transform: "scale(1.04)" }
                  : undefined
              }
              className="h-full w-full object-cover object-center saturate-[1.12] contrast-[1.03]"
            />
          </motion.div>
        )}
      </AnimatePresence>

      <div
        className="absolute inset-0"
        style={{
          background: isLight
            ? "linear-gradient(180deg, rgba(238, 242, 247, 0.48) 0%, rgba(238, 242, 247, 0.66) 50%, rgba(238, 242, 247, 0.86) 100%)"
            : isCinema
              ? "linear-gradient(180deg, rgba(8, 9, 14, 0.22) 0%, rgba(8, 9, 14, 0.42) 45%, rgba(8, 9, 14, 0.62) 78%, rgba(8, 9, 14, 0.80) 100%)"
              : "linear-gradient(180deg, rgba(6, 8, 17, 0.18) 0%, rgba(6, 8, 17, 0.34) 42%, rgba(6, 8, 17, 0.54) 78%, rgba(6, 8, 17, 0.72) 100%)",
        }}
      />
      <div
        className="absolute inset-0"
        style={{
          background: isLight
            ? "radial-gradient(circle at 72% 18%, rgba(56, 189, 248, 0.12) 0%, rgba(238, 242, 247, 0.25) 72%)"
            : isCinema
              ? "radial-gradient(circle at 75% 20%, rgba(245, 158, 11, 0.10) 0%, rgba(8, 9, 14, 0.40) 72%)"
              : "radial-gradient(circle at 72% 22%, rgba(255, 46, 99, 0.08) 0%, rgba(6, 8, 17, 0.34) 72%)",
        }}
      />

      {!paused &&
        particlesEnabled &&
        effectiveMode !== "solid" &&
        (isCinema
          ? CINEMA_EMBERS.map((ember, idx) => (
              <span
                key={`ember-${idx}`}
                className="cinema-ember will-change-transform"
                style={{
                  left: ember.left,
                  width: `${ember.size}px`,
                  height: `${ember.size}px`,
                  animationDuration: ember.duration,
                  animationDelay: ember.delay,
                }}
              />
            ))
          : SAKURA_PETALS.map((petal, idx) => (
              <span
                key={`petal-${idx}`}
                className="sakura-petal will-change-transform"
                style={{
                  left: petal.left,
                  width: `${petal.size}px`,
                  height: `${petal.size}px`,
                  animationDuration: petal.duration,
                  animationDelay: petal.delay,
                }}
              />
            )))}
    </div>
  );
}
