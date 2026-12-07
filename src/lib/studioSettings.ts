import type { NavSection } from "../types/anime";

export type StudioTheme = "dark" | "light";

export type WallpaperScope = "global" | NavSection;

export type WallpaperMode = "auto" | "single" | "slideshow" | "solid";

export interface WallpaperRule {
  mode: WallpaperMode;
  images: string[];
  intervalSec: number;
}

export type BuiltinSoundPreset =
  | "chime"
  | "anime_sparkle"
  | "triumph"
  | "minimal_ping"
  | "custom";

export interface StudioColorPalette {
  anime: string;
  cinema: string;
  manga: string;
  ui: string;
}

export interface StudioSettings {
  theme: StudioTheme;
  colors: StudioColorPalette;
  surfaceOpacity: number; // 45..95
  surfaceBlurPx: number; // 0..18
  wallpapers: {
    opacity: number; // 20..100
    blurPx: number; // 0..16
    particlesEnabled: boolean;
    global: WallpaperRule;
    perTab: Partial<Record<NavSection, WallpaperRule>>;
  };
  notifications: {
    visualEnabled: boolean;
    soundEnabled: boolean;
    soundPreset: BuiltinSoundPreset;
    customAudioPath: string | null;
    volume: number; // 0..100
  };
}

export interface ColorThemePreset {
  id: string;
  namePt: string;
  nameEn: string;
  colors: StudioColorPalette;
}

export const COLOR_THEME_PRESETS: ColorThemePreset[] = [
  {
    id: "yozora_default",
    namePt: "Yozora Padrão",
    nameEn: "Yozora Default",
    colors: {
      anime: "#FF2E63",
      cinema: "#F59E0B",
      manga: "#10B981",
      ui: "#38BDF8",
    },
  },
  {
    id: "tokyo_violet",
    namePt: "Tokyo Violeta",
    nameEn: "Tokyo Violet",
    colors: {
      anime: "#A855F7",
      cinema: "#F472B6",
      manga: "#2DD4BF",
      ui: "#60A5FA",
    },
  },
  {
    id: "ocean_sapphire",
    namePt: "Safira Oceano",
    nameEn: "Ocean Sapphire",
    colors: {
      anime: "#0EA5E9",
      cinema: "#6366F1",
      manga: "#14B8A6",
      ui: "#38BDF8",
    },
  },
  {
    id: "crimson_ember",
    namePt: "Brasa Carmesim",
    nameEn: "Crimson Ember",
    colors: {
      anime: "#EF4444",
      cinema: "#F97316",
      manga: "#22C55E",
      ui: "#FBBF24",
    },
  },
  {
    id: "sakura_studio",
    namePt: "Sakura Rosé",
    nameEn: "Sakura Rosé",
    colors: {
      anime: "#EC4899",
      cinema: "#F59E0B",
      manga: "#34D399",
      ui: "#818CF8",
    },
  },
  {
    id: "emerald_zen",
    namePt: "Esmeralda Zen",
    nameEn: "Emerald Zen",
    colors: {
      anime: "#10B981",
      cinema: "#06B6D4",
      manga: "#84CC16",
      ui: "#2DD4BF",
    },
  },
];

export const DEFAULT_STUDIO_SETTINGS: StudioSettings = {
  theme: "dark",
  colors: {
    anime: "#FF2E63",
    cinema: "#F59E0B",
    manga: "#10B981",
    ui: "#38BDF8",
  },
  surfaceOpacity: 62,
  surfaceBlurPx: 10,
  wallpapers: {
    opacity: 84,
    blurPx: 0,
    particlesEnabled: true,
    global: {
      mode: "auto",
      images: [],
      intervalSec: 12,
    },
    perTab: {},
  },
  notifications: {
    visualEnabled: true,
    soundEnabled: true,
    soundPreset: "chime",
    customAudioPath: null,
    volume: 75,
  },
};

const STUDIO_SETTINGS_KEY = "yozora_studio_settings_v1";
const LIBRARY_PREFS_KEY = "yozora_library_view_prefs_v1";

export function loadStudioSettings(): StudioSettings {
  try {
    const raw = localStorage.getItem(STUDIO_SETTINGS_KEY);
    if (!raw) return DEFAULT_STUDIO_SETTINGS;
    const parsed = JSON.parse(raw) as Partial<StudioSettings>;
    return {
      theme: parsed.theme === "light" ? "light" : "dark",
      colors: {
        ...DEFAULT_STUDIO_SETTINGS.colors,
        ...(parsed.colors ?? {}),
      },
      surfaceOpacity:
        typeof parsed.surfaceOpacity === "number"
          ? Math.min(96, Math.max(40, parsed.surfaceOpacity))
          : DEFAULT_STUDIO_SETTINGS.surfaceOpacity,
      surfaceBlurPx:
        typeof parsed.surfaceBlurPx === "number"
          ? Math.min(18, Math.max(0, parsed.surfaceBlurPx))
          : DEFAULT_STUDIO_SETTINGS.surfaceBlurPx,
      wallpapers: {
        opacity:
          typeof parsed.wallpapers?.opacity === "number"
            ? Math.min(100, Math.max(15, parsed.wallpapers.opacity))
            : DEFAULT_STUDIO_SETTINGS.wallpapers.opacity,
        blurPx:
          typeof parsed.wallpapers?.blurPx === "number"
            ? Math.min(18, Math.max(0, parsed.wallpapers.blurPx))
            : DEFAULT_STUDIO_SETTINGS.wallpapers.blurPx,
        particlesEnabled:
          typeof parsed.wallpapers?.particlesEnabled === "boolean"
            ? parsed.wallpapers.particlesEnabled
            : DEFAULT_STUDIO_SETTINGS.wallpapers.particlesEnabled,
        global: {
          ...DEFAULT_STUDIO_SETTINGS.wallpapers.global,
          ...(parsed.wallpapers?.global ?? {}),
          images: Array.isArray(parsed.wallpapers?.global?.images)
            ? parsed.wallpapers!.global!.images
            : [],
        },
        perTab: parsed.wallpapers?.perTab ?? {},
      },
      notifications: {
        ...DEFAULT_STUDIO_SETTINGS.notifications,
        ...(parsed.notifications ?? {}),
      },
    };
  } catch {
    return DEFAULT_STUDIO_SETTINGS;
  }
}

export function saveStudioSettings(settings: StudioSettings): void {
  try {
    localStorage.setItem(STUDIO_SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // non-blocking
  }
}

export function applyStudioSettingsToDom(settings: StudioSettings): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  root.setAttribute("data-theme", settings.theme);
  root.style.setProperty("--sakura-crimson", settings.colors.anime);
  root.style.setProperty("--accent-anime", settings.colors.anime);
  root.style.setProperty("--accent-cinema", settings.colors.cinema);
  root.style.setProperty("--accent-manga", settings.colors.manga);
  root.style.setProperty("--accent-ui", settings.colors.ui);

  const stageAlpha = (settings.surfaceOpacity / 100).toFixed(2);
  const barAlpha = Math.min(0.95, settings.surfaceOpacity / 100 + 0.14).toFixed(2);
  const panelAlpha = Math.min(0.96, settings.surfaceOpacity / 100 + 0.16).toFixed(2);
  root.style.setProperty("--surface-stage-alpha", stageAlpha);
  root.style.setProperty("--surface-bar-alpha", barAlpha);
  root.style.setProperty("--surface-panel-alpha", panelAlpha);
  root.style.setProperty("--surface-blur", `${settings.surfaceBlurPx}px`);
}

export function resolveWallpaperRuleForSection(
  settings: StudioSettings,
  section: NavSection,
): WallpaperRule {
  return settings.wallpapers.perTab[section] ?? settings.wallpapers.global;
}

export interface LibraryViewPrefs {
  mediaKind: string;
  activeListId: string;
  statusFilter: string;
  sortBy: "recent" | "unread" | "completed" | "total" | "title" | "rating";
  sortDir: "desc" | "asc";
}

export const DEFAULT_LIBRARY_VIEW_PREFS: LibraryViewPrefs = {
  mediaKind: "all",
  activeListId: "all",
  statusFilter: "all",
  sortBy: "recent",
  sortDir: "desc",
};

export function loadLibraryViewPrefs(): LibraryViewPrefs {
  try {
    const raw = localStorage.getItem(LIBRARY_PREFS_KEY);
    if (!raw) return DEFAULT_LIBRARY_VIEW_PREFS;
    const p = JSON.parse(raw) as Partial<LibraryViewPrefs>;
    const validSort =
      p.sortBy === "recent" ||
      p.sortBy === "unread" ||
      p.sortBy === "completed" ||
      p.sortBy === "total" ||
      p.sortBy === "title" ||
      p.sortBy === "rating"
        ? p.sortBy
        : "recent";
    return {
      mediaKind: typeof p.mediaKind === "string" ? p.mediaKind : "all",
      activeListId: typeof p.activeListId === "string" ? p.activeListId : "all",
      statusFilter: typeof p.statusFilter === "string" ? p.statusFilter : "all",
      sortBy: validSort,
      sortDir: p.sortDir === "asc" ? "asc" : "desc",
    };
  } catch {
    return DEFAULT_LIBRARY_VIEW_PREFS;
  }
}

export function saveLibraryViewPrefs(prefs: LibraryViewPrefs): void {
  try {
    localStorage.setItem(LIBRARY_PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // non-blocking
  }
}
