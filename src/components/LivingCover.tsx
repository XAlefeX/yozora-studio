import { memo, useMemo } from "react";
import { toCachedCoverUrl } from "../lib/tauri";

interface LivingCoverProps {
  src: string;
  alt: string;
  enabled: boolean;
  genres?: string[];
  seedKey?: string;
  mediaKind?: string;
  loading?: "eager" | "lazy";
  className?: string;
  onError?: () => void;
}

type MotionPreset = {
  motionClass: string;
  auraGradient: string;
  durationSec: number;
};

function pickMotionPreset(genres: string[] = [], seedKey = ""): MotionPreset {
  const joined = genres.join(" ").toLowerCase();
  let hash = 0;
  for (let i = 0; i < seedKey.length; i++) {
    hash = (hash * 31 + seedKey.charCodeAt(i)) | 0;
  }
  const mod = Math.abs(hash) % 4;

  if (
    joined.includes("action") ||
    joined.includes("ação") ||
    joined.includes("martial") ||
    joined.includes("shonen") ||
    joined.includes("war") ||
    joined.includes("guerra")
  ) {
    return {
      motionClass: "living-motion-action",
      auraGradient:
        "radial-gradient(circle at 65% 28%, rgba(255,90,115,0.34), rgba(245,158,11,0.16) 42%, transparent 70%)",
      durationSec: 8.8 + (mod % 3) * 0.9,
    };
  }

  if (
    joined.includes("horror") ||
    joined.includes("terror") ||
    joined.includes("thriller") ||
    joined.includes("suspense") ||
    joined.includes("mystery") ||
    joined.includes("mistério") ||
    joined.includes("psychological") ||
    joined.includes("crime")
  ) {
    return {
      motionClass: "living-motion-ominous",
      auraGradient:
        "radial-gradient(circle at 35% 25%, rgba(168,85,247,0.34), rgba(15,23,42,0.15) 45%, transparent 72%)",
      durationSec: 11.5 + (mod % 3) * 1.1,
    };
  }

  if (
    joined.includes("sci-fi") ||
    joined.includes("ficção") ||
    joined.includes("mecha") ||
    joined.includes("adventure") ||
    joined.includes("aventura")
  ) {
    return {
      motionClass: "living-motion-pan",
      auraGradient:
        "radial-gradient(circle at 70% 25%, rgba(56,189,248,0.34), rgba(16,185,129,0.14) 44%, transparent 72%)",
      durationSec: 11 + (mod % 3) * 1.0,
    };
  }

  // Fantasy / Romance / Drama / Default
  const fallbackClasses = [
    "living-motion-float",
    "living-motion-pan",
    "living-motion-action",
    "living-motion-ominous",
  ];
  return {
    motionClass: fallbackClasses[mod],
    auraGradient:
      "radial-gradient(circle at 50% 22%, rgba(251,191,36,0.28), rgba(244,114,182,0.15) 42%, transparent 70%)",
    durationSec: 10.5 + (mod % 3) * 1.1,
  };
}

export const LivingCover = memo(function LivingCover({
  src,
  alt,
  enabled,
  genres,
  seedKey,
  mediaKind,
  loading = "lazy",
  className = "",
  onError,
}: LivingCoverProps) {
  const cachedSrc = useMemo(
    () =>
      toCachedCoverUrl(src, {
        title: alt,
        kind: mediaKind,
        key: seedKey,
      }),
    [src, alt, mediaKind, seedKey],
  );
  const preset = useMemo(
    () => pickMotionPreset(genres, seedKey ?? alt),
    [genres, seedKey, alt],
  );

  // Stagger animation start slightly per card so posters don't breathe in unison
  const delaySec = useMemo(() => {
    const s = seedKey ?? alt;
    let acc = 0;
    for (let i = 0; i < s.length; i++) acc += s.charCodeAt(i);
    return -((acc % 70) / 10);
  }, [seedKey, alt]);

  if (!enabled) {
    return (
      <img
        src={cachedSrc}
        alt={alt}
        loading={loading}
        decoding="async"
        referrerPolicy="no-referrer"
        onError={onError}
        className={`h-full w-full object-cover transition-transform duration-300 ease-out group-hover:scale-[1.04] ${className}`}
      />
    );
  }

  return (
    <div className="relative h-full w-full overflow-hidden">
      <img
        src={cachedSrc}
        alt={alt}
        loading={loading}
        decoding="async"
        referrerPolicy="no-referrer"
        onError={onError}
        style={{
          animationDuration: `${preset.durationSec}s`,
          animationDelay: `${delaySec}s`,
        }}
        className={`living-cover-img ${preset.motionClass} h-full w-full object-cover ${className}`}
      />
      <div
        className="living-aura-overlay"
        style={{
          background: preset.auraGradient,
          animationDuration: `${preset.durationSec * 0.9}s`,
          animationDelay: `${delaySec}s`,
        }}
      />
    </div>
  );
});
