import { useState } from "react";
import { motion } from "framer-motion";
import {
  Bug,
  Sparkles,
  BookOpen,
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  Clapperboard,
  Compass,
  Globe,
  HardDriveDownload,
  Heart,
  Pause,
  Play,
  Search,
  Settings,
  X,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { formatSpeed } from "../lib/tauri";
import type {
  NavSection,
  P2pSessionSnapshot,
  WallpaperItem,
} from "../types/anime";

interface TopNavBarProps {
  lang: AppLanguage;
  onChangeLang: (lang: AppLanguage) => void;
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  searchValue: string;
  onSearchChange: (value: string) => void;
  searching: boolean;
  p2pSnapshot: P2pSessionSnapshot | null;
  currentWallpaper: WallpaperItem | null;
  wallpaperPaused: boolean;
  onToggleWallpaper: () => void;
  onPrevWallpaper: () => void;
  onNextWallpaper: () => void;
  onOpenWallpaperItem: (item: WallpaperItem) => void;
  favoritesCount?: number;
  onOpenSettings: () => void;
  onOpenFeedback?: () => void;
  /** Versão nova disponível nesta sessão (selo no topo). */
  updateVersion?: string | null;
  onOpenUpdate?: () => void;
}

export function TopNavBar({
  lang,
  onChangeLang,
  activeSection,
  onSelectSection,
  searchValue,
  onSearchChange,
  searching,
  p2pSnapshot,
  currentWallpaper,
  wallpaperPaused,
  onToggleWallpaper,
  onPrevWallpaper,
  onNextWallpaper,
  onOpenWallpaperItem,
  favoritesCount = 0,
  onOpenSettings,
  onOpenFeedback,
  updateVersion,
  onOpenUpdate,
}: TopNavBarProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";
  const [searchFocused, setSearchFocused] = useState(false);
  const searchExpanded = searchFocused || searchValue.trim().length > 0;
  const isCinema = activeSection === "cinema";
  const isManga = activeSection === "manga";
  const isLibrary = activeSection === "library";
  const isSettings = activeSection === "settings";
  const totalInPipeline =
    (p2pSnapshot?.activeCount ?? 0) + (p2pSnapshot?.queuedCount ?? 0);
  const speedBps = p2pSnapshot?.totalDownloadBps ?? 0;

  const navTabs: Array<{
    id: NavSection;
    label: string;
    kanji: string;
    icon: typeof Compass;
    pillColor: string;
    darkText?: boolean;
  }> = [
    {
      id: "explore",
      label: t.navExplore,
      kanji: "アニメ",
      icon: Compass,
      pillColor: "bg-[#FF2E63]",
    },
    {
      id: "cinema",
      label: t.navCinema,
      kanji: "映画",
      icon: Clapperboard,
      pillColor: "bg-[#F59E0B]",
      darkText: true,
    },
    {
      id: "manga",
      label: t.navManga,
      kanji: "漫画",
      icon: BookOpen,
      pillColor: "bg-[#10B981]",
      darkText: true,
    },
    {
      id: "library",
      label: t.navLibrary,
      kanji: "一覧",
      icon: Heart,
      pillColor: "bg-[#38BDF8]",
      darkText: true,
    },
    {
      id: "schedule",
      label: t.navSchedule,
      kanji: "番組表",
      icon: CalendarDays,
      pillColor: "bg-[#FF2E63]",
    },
    {
      id: "downloads",
      label: t.navDownloads,
      kanji: "転送",
      icon: HardDriveDownload,
      pillColor: "bg-[#FF2E63]",
    },
  ];

  return (
    <header className="yozora-bar sticky top-0 z-30 px-3 py-2.5 sm:px-5">
      <div className="mx-auto flex max-w-[1600px] flex-nowrap items-center justify-between gap-2">
        {/* Brand + Single-Row Navigation (Never wraps unevenly!) */}
        <div className="flex shrink-0 items-center gap-2.5">
          <button
            type="button"
            onClick={() => {
              onSearchChange("");
              onSelectSection(isCinema ? "cinema" : isManga ? "manga" : "explore");
            }}
            className="group flex shrink-0 cursor-pointer items-center gap-2 text-left"
          >
            <div
              data-dark-surface="true"
              className={`anime-tab-chip flex h-9 w-9 shrink-0 items-center justify-center bg-[#0D1120] transition-transform duration-150 group-hover:scale-105 ${
                isCinema
                  ? "ring-1 ring-[#F59E0B]/60"
                  : isManga
                    ? "ring-1 ring-[#10B981]/60"
                    : "ring-1 ring-[#FF2E63]/50"
              }`}
            >
              <svg viewBox="0 0 36 36" className="h-5 w-5" aria-hidden="true">
                <circle
                  cx="18"
                  cy="16.5"
                  r="10"
                  fill={isCinema ? "#F59E0B" : isManga ? "#10B981" : "#FF2E63"}
                />
                <circle cx="21" cy="14" r="7.8" fill="#0D1120" />
                <rect x="8.5" y="20" width="19" height="2.2" rx="1.1" fill="#F8F9FC" />
                <rect x="11" y="23.5" width="14" height="1.6" fill="#F8F9FC" />
                <rect x="12.6" y="21.5" width="2" height="8" fill="#F8F9FC" />
                <rect x="21.4" y="21.5" width="2" height="8" fill="#F8F9FC" />
                <polygon
                  points="23,10 23.8,12.2 26,13 23.8,13.8 23,16 22.2,13.8 20,13 22.2,12.2"
                  fill="#FBBF24"
                />
              </svg>
            </div>
            <div className="hidden xl:block">
              <div className="flex items-baseline gap-1">
                <span className="font-display text-base font-bold tracking-tight text-[#F8F9FC]">
                  Yozora
                </span>
                <span
                  className={`font-jp text-[11px] font-bold ${
                    isCinema
                      ? "text-[#F59E0B]"
                      : isManga
                        ? "text-[#10B981]"
                        : "text-[#FF2E63]"
                  }`}
                >
                  {isCinema ? "映画" : isManga ? "漫画" : "夜空"}
                </span>
              </div>
            </div>
          </button>

          <nav
            aria-label={t.navAriaLabel}
            className="flex flex-nowrap items-center gap-0.5 rounded-xl border border-white/[0.12] bg-[#0A0E1B]/72 p-1"
          >
            {navTabs.map((tab) => {
              const Icon = tab.icon;
              const isActive = activeSection === tab.id;
              const isDarkActive = isActive && Boolean(tab.darkText);
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => onSelectSection(tab.id)}
                  className={`relative flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-2 text-[12px] font-semibold whitespace-nowrap transition-colors xl:px-2.5 ${
                    isActive
                      ? isDarkActive
                        ? "text-[#090B12]"
                        : "text-white"
                      : "text-[#C5CBE0] hover:text-white"
                  }`}
                >
                  {isActive && (
                    <motion.span
                      layoutId="yozora-nav-pill"
                      transition={{ type: "spring", bounce: 0, duration: 0.32 }}
                      className={`anime-tab-chip absolute inset-0 ${tab.pillColor}`}
                    />
                  )}
                  <Icon className="relative z-10 h-3.5 w-3.5 shrink-0" strokeWidth={2} />
                  <span className="relative z-10 font-display">{tab.label}</span>

                  {tab.id === "library" && favoritesCount > 0 && (
                    <span
                      className={`relative z-10 rounded px-1 py-0.5 font-mono text-[10px] font-bold ${
                        isActive
                          ? "bg-black/25 text-[#060912]"
                          : "bg-[#38BDF8]/20 text-[#7DD3FC]"
                      }`}
                    >
                      {favoritesCount}
                    </span>
                  )}

                  {tab.id === "downloads" && totalInPipeline > 0 && (
                    <span
                      className={`relative z-10 rounded px-1 py-0.5 font-mono text-[10px] font-semibold ${
                        isActive
                          ? "bg-black/30 text-white"
                          : "bg-[#10B981]/20 text-[#6EE7B7]"
                      }`}
                    >
                      {totalInPipeline}
                      {speedBps > 0 ? ` · ${formatSpeed(speedBps)}` : ""}
                    </span>
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Context-Aware Auto-Expanding Search + Compact Right Controls (Strictly Single Row) */}
        <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5">
          <div
            className={`relative transition-all duration-300 ease-out ${
              searchExpanded
                ? "w-full max-w-[540px] flex-1"
                : "w-36 sm:w-44 lg:w-52 xl:w-60"
            }`}
          >
            <Search
              className={`pointer-events-none absolute top-1/2 left-3 z-10 h-3.5 w-3.5 -translate-y-1/2 ${
                searching
                  ? isCinema
                    ? "animate-pulse text-[#F59E0B]"
                    : isManga
                      ? "animate-pulse text-[#10B981]"
                      : "animate-pulse text-[#FF2E63]"
                  : "text-[#9DA6C2]"
              }`}
              strokeWidth={1.8}
            />
            <input
              type="text"
              value={searchValue}
              onFocus={() => setSearchFocused(true)}
              onBlur={() => setSearchFocused(false)}
              onChange={(e) => {
                onSearchChange(e.target.value);
                if (
                  activeSection !== "explore" &&
                  activeSection !== "cinema" &&
                  activeSection !== "manga" &&
                  activeSection !== "library"
                ) {
                  onSelectSection("explore");
                }
              }}
              placeholder={
                isCinema
                  ? t.searchCinemaPlaceholder
                  : isManga
                    ? t.searchMangaPlaceholder
                    : isLibrary
                      ? t.searchLibraryPlaceholder
                      : t.searchPlaceholder
              }
              className={`h-9 w-full rounded-xl border bg-[#0B0F1D]/85 pr-8 pl-9 text-xs text-[#F8F9FC] placeholder-[#858EA8] backdrop-blur-md transition-all duration-200 sm:text-sm ${
                searchExpanded
                  ? isCinema
                    ? "border-[#F59E0B] shadow-lg shadow-[#F59E0B]/15"
                    : isManga
                      ? "border-[#10B981] shadow-lg shadow-[#10B981]/15"
                      : isLibrary
                        ? "border-[#38BDF8] shadow-lg shadow-[#38BDF8]/15"
                        : "border-[#FF2E63] shadow-lg shadow-[#FF2E63]/15"
                  : "border-white/[0.15]"
              }`}
            />
            {searchValue && (
              <button
                type="button"
                aria-label={t.clearSearch}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => onSearchChange("")}
                className="absolute top-1/2 right-2 z-10 flex h-5 w-5 -translate-y-1/2 cursor-pointer items-center justify-center rounded-md text-[#9DA6C2] hover:bg-white/10 hover:text-white"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          {/* PT-BR / EN Language Switcher */}
          <div
            title={t.langToggleTitle}
            className="flex h-9 shrink-0 items-center gap-0.5 rounded-xl border border-white/[0.14] bg-[#0B0F1D]/78 p-1 backdrop-blur-md"
          >
            <Globe className="mx-1 hidden h-3.5 w-3.5 text-[#9DA6C2] xl:block" />
            {(["pt-BR", "en"] as const).map((code) => {
              const active = lang === code;
              return (
                <button
                  key={code}
                  type="button"
                  onClick={() => onChangeLang(code)}
                  className={`anime-tab-chip h-7 cursor-pointer px-2 font-display text-[11px] font-bold transition-colors ${
                    active
                      ? isCinema
                        ? "bg-[#F59E0B] text-[#090B12]"
                        : isManga
                          ? "bg-[#10B981] text-[#06120E]"
                          : "bg-[#FF2E63] text-white"
                      : "text-[#C5CBE0] hover:text-white"
                  }`}
                >
                  {code === "pt-BR" ? "PT" : "EN"}
                </button>
              );
            })}
          </div>

          {/* Interactive 4K Wallpaper Switcher (only on wide 2xl+ screens so bar NEVER wraps!) */}
          {currentWallpaper && !searchExpanded && (
            <div className="hidden items-center gap-0.5 rounded-xl border border-white/[0.14] bg-[#0B0F1D]/76 px-1.5 py-1 backdrop-blur-md 2xl:flex">
              <button
                type="button"
                title={t.prevWallpaper}
                onClick={onPrevWallpaper}
                className="flex h-7 w-6 cursor-pointer items-center justify-center rounded text-[#C5CBE0] hover:bg-white/10 hover:text-white"
              >
                <ChevronLeft className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => onOpenWallpaperItem(currentWallpaper)}
                title={t.openWallpaperAnime}
                className={`max-w-[130px] cursor-pointer truncate px-1 text-left text-[11.5px] font-medium text-[#E2E6F3] ${
                  isCinema ? "hover:text-[#FBBF24]" : "hover:text-[#FF6B8B]"
                }`}
              >
                {currentWallpaper.title}
              </button>
              <button
                type="button"
                title={t.nextWallpaper}
                onClick={onNextWallpaper}
                className="flex h-7 w-6 cursor-pointer items-center justify-center rounded text-[#C5CBE0] hover:bg-white/10 hover:text-white"
              >
                <ChevronRight className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={onToggleWallpaper}
                title={wallpaperPaused ? t.resumeWallpaper : t.pauseWallpaper}
                className={`flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg bg-white/[0.06] hover:bg-white/[0.14] ${
                  isCinema ? "text-[#FBBF24]" : "text-[#FF6B8B]"
                }`}
              >
                {wallpaperPaused ? (
                  <Play className="h-3.5 w-3.5" />
                ) : (
                  <Pause className="h-3.5 w-3.5" />
                )}
              </button>
            </div>
          )}

          {updateVersion && onOpenUpdate && (
            <button
              type="button"
              onClick={onOpenUpdate}
              title={pt ? `Atualização disponível: ${updateVersion}` : `Update available: ${updateVersion}`}
              className="inline-flex h-9 shrink-0 cursor-pointer items-center gap-1.5 rounded-xl border border-[#10B981]/60 bg-[#10B981]/15 px-3 text-xs font-semibold text-[#6EE7B7] hover:bg-[#10B981]/25"
            >
              <Sparkles className="h-4 w-4" />
              <span className="hidden lg:inline">{pt ? "Atualizar" : "Update"}</span>
            </button>
          )}

          {onOpenFeedback && (
            <button
              type="button"
              onClick={onOpenFeedback}
              title={pt ? "Relatar bug / Sugerir melhoria" : "Report bug / Suggest"}
              aria-label={pt ? "Relatar bug" : "Report bug"}
              className="inline-flex h-9 w-9 shrink-0 cursor-pointer items-center justify-center rounded-xl border border-white/[0.15] bg-[#0B0F1D]/78 text-[#C5CBE0] hover:border-[#FF2E63]/60 hover:text-white"
            >
              <Bug className="h-4 w-4" />
            </button>
          )}

          {/* Dedicated Settings Hub Gear Button */}
          <button
            type="button"
            onClick={onOpenSettings}
            title={
              pt
                ? "Configurações (Tema, Cores, Wallpapers, Som, Pastas, Nuvem e Celular)"
                : "Settings (Theme, Colors, Wallpapers, Sound, Folders, Cloud & Mobile)"
            }
            aria-label={pt ? "Configurações" : "Settings"}
            className={`inline-flex h-9 w-9 shrink-0 cursor-pointer items-center justify-center rounded-xl border transition-all ${
              isSettings
                ? "border-[#38BDF8] bg-[#38BDF8] text-[#060912] shadow-md shadow-[#38BDF8]/30"
                : "border-white/[0.15] bg-[#0B0F1D]/78 text-[#C5CBE0] hover:border-[#38BDF8]/60 hover:text-white"
            }`}
          >
            <Settings
              className={`h-4 w-4 transition-transform duration-300 ${
                isSettings ? "rotate-45" : "hover:rotate-45"
              }`}
            />
          </button>
        </div>
      </div>
    </header>
  );
}
