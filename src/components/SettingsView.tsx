import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Bell,
  BookOpen,
  CheckCircle2,
  Cloud,
  CloudDownload,
  CloudUpload,
  Copy,
  Database,
  ExternalLink,
  Film,
  FolderOpen,
  Globe,
  HardDrive,
  Image as ImageIcon,
  KeyRound,
  Layers,
  Loader2,
  Moon,
  Music,
  Languages,
  MonitorCog,
  Palette,
  PlayCircle,
  Play,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Sun,
  Trash2,
  Tv,
  Upload,
  Volume2,
  Wifi,
  WifiOff,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { playDownloadNotificationSound } from "../lib/soundEngine";
import {
  COLOR_THEME_PRESETS,
  DEFAULT_STUDIO_SETTINGS,
  type BuiltinSoundPreset,
  type StudioSettings,
  type WallpaperMode,
  type WallpaperRule,
  type WallpaperScope,
} from "../lib/studioSettings";
import {
  api,
  formatBytes,
  pickFileDialog,
  pickFolderDialog,
  pickMultipleFilesDialog,
  saveFileDialog,
  toLocalFileUrl,
} from "../lib/tauri";
import type {
  CloudAccountConfig,
  CloudProviderCatalogItem,
  CloudQuotaStatus,
  CoverCacheStats,
  DetectedLocalCloudFolder,
  LibrarySettings,
  MediaDownloadDirs,
  MobileSyncStatus,
  NavSection,
} from "../types/anime";
import { PlayerSettingsTab } from "./settings/PlayerSettingsTab";
import { SystemSettingsTab } from "./settings/SystemSettingsTab";
import { TranslationSettingsTab } from "./settings/TranslationSettingsTab";

export type SettingsTabId =
  | "appearance"
  | "wallpapers"
  | "notifications"
  | "storage"
  | "cloud"
  | "mobile"
  | "translation"
  | "player"
  | "system";

interface SettingsViewProps {
  lang: AppLanguage;
  onChangeLang: (lang: AppLanguage) => void;
  initialTab?: SettingsTabId;
  tabNonce?: number;
  studioSettings: StudioSettings;
  onUpdateStudioSettings: (next: StudioSettings) => void;
  librarySettings: LibrarySettings;
  onUpdateLibrarySettings: (next: LibrarySettings) => Promise<void>;
  mediaDirs: MediaDownloadDirs;
  onChooseAnimeFolder: () => void;
  onChooseCinemaFolder: () => void;
  onChooseMangaFolder: () => void;
  cloudAccounts: CloudAccountConfig[];
  onRefreshLibraryState: () => Promise<void>;
  onToast: (
    title: string,
    desc?: string,
    tone?: "info" | "success" | "error",
  ) => void;
  onCheckUpdate?: () => Promise<void>;
  onOpenFeedback?: () => void;
}

export function SettingsView({
  lang,
  onChangeLang,
  initialTab = "appearance",
  tabNonce = 0,
  studioSettings,
  onUpdateStudioSettings,
  librarySettings,
  onUpdateLibrarySettings,
  mediaDirs,
  onChooseAnimeFolder,
  onChooseCinemaFolder,
  onChooseMangaFolder,
  cloudAccounts,
  onRefreshLibraryState,
  onToast,
  onCheckUpdate,
  onOpenFeedback,
}: SettingsViewProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";

  const [activeTab, setActiveTab] = useState<SettingsTabId>(initialTab);
  useEffect(() => {
    setActiveTab(initialTab);
  }, [initialTab, tabNonce]);

  // Wallpapers tab scope selector
  const [wpScope, setWpScope] = useState<WallpaperScope>("global");
  const [wpUrlInput, setWpUrlInput] = useState("");

  // Storage / Cover Cache
  const [coverCacheStats, setCoverCacheStats] = useState<CoverCacheStats | null>(
    null,
  );
  const [clearingCoverCache, setClearingCoverCache] = useState(false);

  // Mihon & Local Backup
  const [mihonOnlyFavs, setMihonOnlyFavs] = useState(true);
  const [importingMihon, setImportingMihon] = useState(false);
  const [repairingCovers, setRepairingCovers] = useState(false);
  const [exportingLocal, setExportingLocal] = useState(false);
  const [restoringLocal, setRestoringLocal] = useState(false);

  // Multi-Cloud Sync
  const [providers, setProviders] = useState<CloudProviderCatalogItem[]>([]);
  const [localCloudFolders, setLocalCloudFolders] = useState<
    DetectedLocalCloudFolder[]
  >([]);
  const [quotas, setQuotas] = useState<Record<string, CloudQuotaStatus>>({});
  const [busyAccountId, setBusyAccountId] = useState<string | null>(null);
  const [addProvider, setAddProvider] = useState<string>("local_cloud");
  const [addDisplayName, setAddDisplayName] = useState("");
  const [addClientId, setAddClientId] = useState("");
  const [addClientSecret, setAddClientSecret] = useState("");
  const [addWebdavUrl, setAddWebdavUrl] = useState("");
  const [addUsername, setAddUsername] = useState("");
  const [addPassword, setAddPassword] = useState("");
  const [addAccessToken, setAddAccessToken] = useState("");
  const [addLocalPath, setAddLocalPath] = useState("");
  const [connectingCloud, setConnectingCloud] = useState(false);
  const [cloudConnectError, setCloudConnectError] = useState<string | null>(null);
  const [cloudActionError, setCloudActionError] = useState<string | null>(null);

  // Mobile Kotlin Sync
  const [mobileSync, setMobileSync] = useState<MobileSyncStatus | null>(null);
  const [busyMobileSync, setBusyMobileSync] = useState(false);

  useEffect(() => {
    void Promise.all([
      api.cloudListProviders().then(setProviders).catch(() => {}),
      api.cloudDetectLocalFolders().then(setLocalCloudFolders).catch(() => {}),
      api.mobileSyncGetStatus().then(setMobileSync).catch(() => {}),
      api.getCoverCacheStats().then(setCoverCacheStats).catch(() => {}),
    ]);
  }, []);

  const extractConsoleUrl = (msg: string | null): string | null => {
    if (!msg) return null;
    const m = msg.match(
      /https:\/\/console\.(?:developers|cloud)\.google\.com\/[^\s)\]"']+/i,
    );
    return m ? m[0].replace(/[.,;]+$/, "") : null;
  };

  // Helper to read/update wallpaper rule for currently selected scope
  const currentScopeHasOverride =
    wpScope !== "global" &&
    Boolean(studioSettings.wallpapers.perTab[wpScope as NavSection]);
  const currentRule: WallpaperRule =
    wpScope === "global"
      ? studioSettings.wallpapers.global
      : (studioSettings.wallpapers.perTab[wpScope as NavSection] ??
        studioSettings.wallpapers.global);

  const updateRuleForScope = (nextRule: WallpaperRule) => {
    if (wpScope === "global") {
      onUpdateStudioSettings({
        ...studioSettings,
        wallpapers: {
          ...studioSettings.wallpapers,
          global: nextRule,
        },
      });
    } else {
      onUpdateStudioSettings({
        ...studioSettings,
        wallpapers: {
          ...studioSettings.wallpapers,
          perTab: {
            ...studioSettings.wallpapers.perTab,
            [wpScope]: nextRule,
          },
        },
      });
    }
  };

  const clearTabWallpaperOverride = () => {
    if (wpScope === "global") return;
    const nextPerTab = { ...studioSettings.wallpapers.perTab };
    delete nextPerTab[wpScope as NavSection];
    onUpdateStudioSettings({
      ...studioSettings,
      wallpapers: {
        ...studioSettings.wallpapers,
        perTab: nextPerTab,
      },
    });
  };

  const handlePickSingleWallpaper = async () => {
    const file = await pickFileDialog(
      pt ? "Escolher imagem de papel de parede" : "Choose wallpaper image",
      [
        {
          name: pt ? "Imagens" : "Images",
          extensions: ["png", "jpg", "jpeg", "webp", "avif", "bmp", "gif"],
        },
      ],
    );
    if (!file) return;
    updateRuleForScope({
      ...currentRule,
      mode: "single",
      images: [file],
    });
  };

  const handlePickMultipleWallpapers = async () => {
    const files = await pickMultipleFilesDialog(
      pt
        ? "Selecionar várias imagens para o slideshow de fundo"
        : "Select multiple images for wallpaper slideshow",
      [
        {
          name: pt ? "Imagens" : "Images",
          extensions: ["png", "jpg", "jpeg", "webp", "avif", "bmp", "gif"],
        },
      ],
    );
    if (files.length === 0) return;
    const merged = Array.from(new Set([...currentRule.images, ...files]));
    updateRuleForScope({
      ...currentRule,
      mode: merged.length > 1 ? "slideshow" : "single",
      images: merged,
    });
  };

  const handleAddWallpaperUrl = () => {
    const u = wpUrlInput.trim();
    if (!u.startsWith("http")) return;
    const merged = Array.from(new Set([...currentRule.images, u]));
    updateRuleForScope({
      ...currentRule,
      mode: merged.length > 1 ? "slideshow" : "single",
      images: merged,
    });
    setWpUrlInput("");
  };

  const handleRemoveWallpaperAt = (idx: number) => {
    const nextImages = currentRule.images.filter((_, i) => i !== idx);
    updateRuleForScope({
      ...currentRule,
      mode:
        nextImages.length === 0
          ? "auto"
          : nextImages.length === 1 && currentRule.mode === "slideshow"
            ? "single"
            : currentRule.mode,
      images: nextImages,
    });
  };

  const handlePickCustomAudio = async () => {
    const file = await pickFileDialog(
      pt
        ? "Escolher áudio personalizado para notificação de download"
        : "Choose custom notification sound file",
      [
        {
          name: pt ? "Arquivos de Áudio" : "Audio Files",
          extensions: ["mp3", "wav", "ogg", "flac", "m4a", "aac", "opus"],
        },
      ],
    );
    if (!file) return;
    const nextNotif = {
      ...studioSettings.notifications,
      soundEnabled: true,
      soundPreset: "custom" as BuiltinSoundPreset,
      customAudioPath: file,
    };
    onUpdateStudioSettings({
      ...studioSettings,
      notifications: nextNotif,
    });
    void playDownloadNotificationSound({
      preset: "custom",
      customAudioPath: file,
      volumePct: nextNotif.volume,
    });
  };

  // Cloud & Backup handlers
  const handleImportMihon = async () => {
    const file = await pickFileDialog(
      pt
        ? "Selecionar Backup do Mihon / Tachiyomi (.tachibk)"
        : "Select Mihon / Tachiyomi Backup (.tachibk)",
      [{ name: "Mihon Backup", extensions: ["tachibk", "proto", "gz"] }],
    );
    if (!file) return;
    setImportingMihon(true);
    try {
      const rep = await api.libraryImportMihonBackup(file, mihonOnlyFavs);
      await onRefreshLibraryState();
      onToast(
        pt ? "Backup do Mihon importado!" : "Mihon backup imported!",
        pt
          ? `${rep.importedCount} novos · ${rep.updatedCount} atualizados · ${rep.categoriesCreated} categorias · ${rep.totalReadChaptersImported.toLocaleString("pt-BR")} caps lidos`
          : `${rep.importedCount} imported · ${rep.updatedCount} updated · ${rep.categoriesCreated} categories · ${rep.totalReadChaptersImported.toLocaleString()} read chapters`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setImportingMihon(false);
    }
  };

  const handleRepairLibraryCovers = async () => {
    setRepairingCovers(true);
    try {
      const rep = await api.libraryRepairCovers(1200);
      await onRefreshLibraryState();
      onToast(
        pt ? "Capas HD oficiais atualizadas!" : "Official HD covers repaired!",
        pt
          ? `${rep.repaired} reparadas · ${rep.alreadyOfficial} capas oficiais no total`
          : `${rep.repaired} repaired · ${rep.alreadyOfficial} official covers total`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setRepairingCovers(false);
    }
  };

  const handleExportLocalFile = async () => {
    const dest = await saveFileDialog(
      pt ? "Salvar Backup Completo do Yozora" : "Save Full Yozora Backup",
      "yozora-backup.json.gz",
      [
        { name: "Yozora Compact Backup (.json.gz)", extensions: ["gz"] },
        { name: "JSON Backup (.json)", extensions: ["json"] },
      ],
    );
    if (!dest) return;
    setExportingLocal(true);
    try {
      const size = await api.libraryExportBackupFile(dest);
      onToast(
        pt ? "Backup salvo com sucesso!" : "Backup exported!",
        `${dest} (${formatBytes(size)})`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setExportingLocal(false);
    }
  };

  const handleRestoreLocalFile = async () => {
    const file = await pickFileDialog(
      pt
        ? "Restaurar Backup (.json.gz, .json ou .tachibk)"
        : "Restore Backup (.json.gz, .json, or .tachibk)",
      [{ name: "Backups", extensions: ["gz", "json", "tachibk"] }],
    );
    if (!file) return;
    setRestoringLocal(true);
    try {
      const res = await api.libraryImportBackupFile(file);
      await onRefreshLibraryState();
      onToast(
        pt ? "Backup restaurado!" : "Backup restored!",
        pt
          ? `${res.added} itens restaurados · ${res.updated} mesclados`
          : `${res.added} restored · ${res.updated} merged`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setRestoringLocal(false);
    }
  };

  const handleQuickConnectLocalCloud = async (folder: DetectedLocalCloudFolder) => {
    setConnectingCloud(true);
    try {
      await api.cloudSaveAccount({
        id: `${folder.provider}_${Date.now()}`,
        provider: folder.provider,
        displayName: folder.label,
        accountEmail: null,
        clientId: null,
        accessToken: null,
        refreshToken: null,
        webdavUrl: null,
        username: null,
        password: null,
        localSyncPath: folder.path,
        lastSyncedAt: null,
        lastUsedBytes: null,
        lastTotalBytes: null,
        lastFreeBytes: null,
      });
      await onRefreshLibraryState();
      onToast(
        pt ? "Nuvem conectada!" : "Cloud connected!",
        `${folder.label} (${folder.path})`,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setConnectingCloud(false);
    }
  };

  const handleAddCloudAccount = async (e: React.FormEvent) => {
    e.preventDefault();
    setCloudConnectError(null);
    if (
      addProvider === "google_drive" &&
      addClientId.trim() &&
      !addLocalPath.trim() &&
      !addClientSecret.trim()
    ) {
      const msg = pt
        ? "Cole também a Chave secreta do cliente (Client Secret — começa com GOCSPX-...)."
        : "Please also paste your Google Client Secret (starts with GOCSPX-...).";
      setCloudConnectError(msg);
      return;
    }

    setConnectingCloud(true);
    try {
      if (
        (addProvider === "google_drive" ||
          addProvider === "onedrive" ||
          addProvider === "dropbox") &&
        addClientId.trim() &&
        !addLocalPath.trim()
      ) {
        await api.cloudConnectOauthPkce(
          addProvider,
          addClientId.trim(),
          addClientSecret.trim() || undefined,
          addDisplayName.trim() || undefined,
        );
      } else {
        const provLabel =
          providers.find((p) => p.id === addProvider)?.name ?? addProvider;
        await api.cloudSaveAccount({
          id: `${addProvider}_${Date.now()}`,
          provider: addProvider,
          displayName: addDisplayName.trim() || provLabel,
          accountEmail: null,
          clientId: addClientId.trim() || null,
          clientSecret: addClientSecret.trim() || null,
          accessToken: addAccessToken.trim() || null,
          refreshToken: null,
          webdavUrl: addWebdavUrl.trim() || null,
          username: addUsername.trim() || null,
          password: addPassword.trim() || null,
          localSyncPath: addLocalPath.trim() || null,
          lastSyncedAt: null,
          lastUsedBytes: null,
          lastTotalBytes: null,
          lastFreeBytes: null,
        });
      }
      setAddDisplayName("");
      setAddAccessToken("");
      setAddPassword("");
      setAddClientSecret("");
      setAddLocalPath("");
      await onRefreshLibraryState();
      onToast(
        pt ? "Conta em nuvem conectada!" : "Cloud account connected!",
        undefined,
        "success",
      );
    } catch (err) {
      const errMsg = String(err);
      setCloudConnectError(errMsg);
      onToast(pt ? "Erro ao conectar nuvem" : "Cloud error", errMsg, "error");
    } finally {
      setConnectingCloud(false);
    }
  };

  const handleCheckQuota = async (acc: CloudAccountConfig) => {
    setBusyAccountId(acc.id);
    setCloudActionError(null);
    try {
      const q = await api.cloudCheckQuota(acc.id);
      setQuotas((prev) => ({ ...prev, [acc.id]: q }));
      await onRefreshLibraryState();
      onToast(
        q.hasEnoughSpace
          ? pt
            ? "Espaço verificado!"
            : "Space verified!"
          : pt
            ? "Espaço insuficiente!"
            : "Insufficient space!",
        `${formatBytes(q.freeBytes)} ${pt ? "livres de" : "free of"} ${formatBytes(q.totalBytes)}`,
        q.hasEnoughSpace ? "success" : "error",
      );
    } catch (err) {
      const msg = String(err);
      setCloudActionError(msg);
      onToast(t.errorTitle, msg, "error");
    } finally {
      setBusyAccountId(null);
    }
  };

  const handleCloudUpload = async (acc: CloudAccountConfig) => {
    setBusyAccountId(acc.id);
    setCloudActionError(null);
    try {
      const res = await api.cloudSyncUpload(acc.id);
      await onRefreshLibraryState();
      onToast(
        pt ? "Sincronizado na nuvem!" : "Synced to cloud!",
        `${formatBytes(res.uploadedBytes)} → ${res.remoteLocation}`,
        "success",
      );
    } catch (err) {
      const msg = String(err);
      setCloudActionError(msg);
      onToast(pt ? "Falha ao sincronizar" : "Sync failed", msg, "error");
    } finally {
      setBusyAccountId(null);
    }
  };

  const handleCloudRestore = async (acc: CloudAccountConfig) => {
    setBusyAccountId(acc.id);
    setCloudActionError(null);
    try {
      const res = await api.cloudSyncRestore(acc.id);
      await onRefreshLibraryState();
      onToast(
        pt ? "Backup restaurado da nuvem!" : "Restored from cloud!",
        pt
          ? `${res.added} adicionados · ${res.updated} atualizados`
          : `${res.added} added · ${res.updated} updated`,
        "success",
      );
    } catch (err) {
      const msg = String(err);
      setCloudActionError(msg);
      onToast(pt ? "Falha ao restaurar" : "Restore failed", msg, "error");
    } finally {
      setBusyAccountId(null);
    }
  };

  const handleClearCoverCache = async () => {
    setClearingCoverCache(true);
    try {
      const removed = await api.clearCoverCache();
      const fresh = await api.getCoverCacheStats();
      setCoverCacheStats(fresh);
      onToast(
        pt ? "Cache de capas limpo!" : "Cover cache cleared!",
        pt ? `${removed} arquivo(s) removido(s)` : `${removed} file(s) removed`,
        "info",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setClearingCoverCache(false);
    }
  };

  const handleToggleMobileSync = async () => {
    setBusyMobileSync(true);
    try {
      const next = mobileSync?.running
        ? await api.mobileSyncStop()
        : await api.mobileSyncStart(47832);
      setMobileSync(next);
      onToast(
        next.running
          ? pt
            ? "Servidor Mobile LAN iniciado!"
            : "Mobile LAN Server started!"
          : pt
            ? "Servidor Mobile parado"
            : "Mobile LAN Server stopped",
        next.running ? next.baseUrl : undefined,
        "info",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setBusyMobileSync(false);
    }
  };

  const handleRegenerateMobilePin = async () => {
    setBusyMobileSync(true);
    try {
      const next = await api.mobileSyncRegeneratePin();
      setMobileSync(next);
      onToast(
        pt ? "Novo PIN gerado!" : "New PIN generated!",
        next.pairingPin,
        "success",
      );
    } catch (err) {
      onToast(t.errorTitle, String(err), "error");
    } finally {
      setBusyMobileSync(false);
    }
  };

  const sidebarItems: Array<{
    id: SettingsTabId;
    label: string;
    desc: string;
    icon: typeof Palette;
    badge?: string;
  }> = [
    {
      id: "appearance",
      label: pt ? "Aparência & Cores" : "Appearance & Colors",
      desc: pt ? "Tema Claro/Escuro e paleta" : "Light/Dark theme & palette",
      icon: Palette,
    },
    {
      id: "wallpapers",
      label: pt ? "Papéis de Parede" : "Wallpapers",
      desc: pt ? "Global ou por aba (único / vários)" : "Global or per-tab",
      icon: ImageIcon,
    },
    {
      id: "notifications",
      label: pt ? "Notificações & Som" : "Notifications & Sound",
      desc: pt ? "Áudio ao concluir downloads" : "Download completion sound",
      icon: Bell,
    },
    {
      id: "storage",
      label: pt ? "Pastas & Cache" : "Folders & Storage",
      desc: pt ? "Animes, Cinema, Mangás e idioma" : "Paths, cache & language",
      icon: FolderOpen,
    },
    {
      id: "system",
      label: pt ? "Sistema & Atualizações" : "System & Updates",
      desc: pt ? "Bandeja, iniciar com o Windows, versão" : "Tray, start with Windows, version",
      icon: MonitorCog,
    },
    {
      id: "player",
      label: pt ? "Player & Streaming" : "Player & Streaming",
      desc: pt ? "Assistir no app, RAM/disco, Anime4K" : "In-app player, RAM/disk, Anime4K",
      icon: PlayCircle,
    },
    {
      id: "translation",
      label: pt ? "Tradução" : "Translation",
      desc: pt ? "Tradutor de mangás (OCR e IA)" : "Manga translator (OCR & AI)",
      icon: Languages,
    },
    {
      id: "cloud",
      label: pt ? "Nuvem & Backups" : "Cloud & Backups",
      desc: pt ? "Drive, Mihon (.tachibk) e nuvem" : "Drive, Mihon & backups",
      icon: Cloud,
      badge: cloudAccounts.length > 0 ? String(cloudAccounts.length) : undefined,
    },
    {
      id: "mobile",
      label: pt ? "Celular (App Kotlin)" : "Mobile (Kotlin App)",
      desc: pt ? "Sincronia LAN PC ↔ Android" : "PC ↔ Android LAN sync",
      icon: Smartphone,
      badge: mobileSync?.running ? "ON" : undefined,
    },
  ];

  const wallpaperScopes: Array<{ id: WallpaperScope; label: string }> = [
    { id: "global", label: pt ? "Global (Padrão)" : "Global (Default)" },
    { id: "explore", label: pt ? "Animes" : "Anime" },
    { id: "cinema", label: pt ? "Filmes & Séries" : "Movies & TV" },
    { id: "manga", label: pt ? "Mangás" : "Manga" },
    { id: "library", label: pt ? "Listas" : "Lists" },
    { id: "schedule", label: pt ? "Agenda" : "Schedule" },
    { id: "downloads", label: "Downloads" },
  ];

  return (
    <section className="yozora-stage rounded-2xl p-4 sm:p-6">
      <div className="mb-5 flex flex-wrap items-center justify-between gap-3 border-b border-white/10 pb-4">
        <div>
          <h1 className="font-display text-2xl font-extrabold text-white">
            {pt ? "Configurações do Yozora" : "Yozora Settings"}
          </h1>
          <p className="mt-0.5 text-xs text-[#9DA6C2]">
            {pt
              ? "Personalize aparência, cores, papéis de parede por aba, áudio de notificações, pastas, nuvem e sincronização mobile."
              : "Customize theme, colors, per-tab wallpapers, notification sounds, folders, cloud backups, and mobile sync."}
          </p>
        </div>

        <button
          type="button"
          onClick={() => {
            onUpdateStudioSettings(DEFAULT_STUDIO_SETTINGS);
            onToast(
              pt ? "Padrões restaurados!" : "Defaults restored!",
              pt
                ? "Tema, cores, wallpapers e sons voltaram ao padrão original."
                : "Theme, colors, wallpapers, and sounds reset to defaults.",
              "info",
            );
          }}
          className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border border-white/15 bg-white/[0.05] px-3 text-xs font-semibold text-[#C5CBE0] hover:border-[#38BDF8] hover:text-white"
        >
          <RotateCcw className="h-3.5 w-3.5" />
          <span>{pt ? "Restaurar Tudo Padrão" : "Reset All Defaults"}</span>
        </button>
      </div>

      <div className="grid gap-6 lg:grid-cols-[240px_1fr]">
        {/* Left Settings Rail */}
        <aside className="flex flex-row gap-1.5 overflow-x-auto pb-1 lg:flex-col lg:overflow-visible lg:pb-0">
          {sidebarItems.map((item) => {
            const Icon = item.icon;
            const active = activeTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setActiveTab(item.id)}
                className={`flex shrink-0 cursor-pointer items-center gap-3 rounded-xl border px-3.5 py-2.5 text-left transition-colors lg:w-full ${
                  active
                    ? "border-[#38BDF8]/60 bg-[#38BDF8]/18 text-white"
                    : "border-transparent bg-transparent text-[#C5CBE0] hover:border-white/10 hover:bg-white/[0.05] hover:text-white"
                }`}
              >
                <Icon
                  className={`h-4 w-4 shrink-0 ${active ? "text-[#38BDF8]" : "text-[#858EA8]"}`}
                />
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="truncate font-display text-xs font-bold">
                      {item.label}
                    </span>
                    {item.badge && (
                      <span className="rounded bg-[#10B981]/25 px-1.5 py-0.5 font-mono text-[9.5px] font-bold text-[#6EE7B7]">
                        {item.badge}
                      </span>
                    )}
                  </div>
                  <div className="hidden truncate text-[10.5px] text-[#858EA8] lg:block">
                    {item.desc}
                  </div>
                </div>
              </button>
            );
          })}
        </aside>

        {/* Right Focused Pane */}
        <div className="min-w-0 space-y-5">
          {/* ==============================================================
              1. APPEARANCE & COLORS
             ============================================================== */}
          {activeTab === "appearance" && (
            <div className="space-y-5">
              {/* Theme Mode Cards */}
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5">
                <h2 className="font-display text-base font-bold text-white">
                  {pt ? "Tema da Interface" : "Interface Theme"}
                </h2>
                <p className="mt-0.5 text-xs text-[#9DA6C2]">
                  {pt
                    ? "Alterne instantaneamente entre o modo Escuro cinematográfico e o modo Claro limpo."
                    : "Switch instantly between cinematic Dark mode and crisp Light mode."}
                </p>

                <div className="mt-4 grid gap-3 sm:grid-cols-2">
                  {[
                    {
                      id: "dark" as const,
                      title: pt ? "Escuro (Yozora Night)" : "Dark (Yozora Night)",
                      desc: pt
                        ? "Ideal para maratonas noturnas, leitura e destaque nas capas."
                        : "Ideal for night watching, reading, and vivid poster contrast.",
                      icon: Moon,
                      previewBg: "bg-[#090D1A] border-white/15",
                      previewBar: "bg-[#172038]",
                    },
                    {
                      id: "light" as const,
                      title: pt ? "Claro (Daylight Studio)" : "Light (Daylight Studio)",
                      desc: pt
                        ? "Superfícies luminosas em porcelana e texto escuro nítido."
                        : "Clean porcelain surfaces with crisp dark typography.",
                      icon: Sun,
                      previewBg: "bg-[#eef2f7] border-slate-300",
                      previewBar: "bg-white",
                    },
                  ].map((opt) => {
                    const Icon = opt.icon;
                    const active = studioSettings.theme === opt.id;
                    return (
                      <button
                        key={opt.id}
                        type="button"
                        onClick={() =>
                          onUpdateStudioSettings({
                            ...studioSettings,
                            theme: opt.id,
                          })
                        }
                        className={`flex cursor-pointer items-start gap-3.5 rounded-xl border p-4 text-left transition-all ${
                          active
                            ? "border-[#38BDF8] bg-[#38BDF8]/14 ring-1 ring-[#38BDF8]/50"
                            : "border-white/12 bg-[#070B16] hover:border-white/25"
                        }`}
                      >
                        <div
                          data-dark-surface={opt.id === "dark" ? "true" : undefined}
                          className={`flex h-12 w-16 shrink-0 flex-col justify-between rounded-lg border p-1.5 ${opt.previewBg}`}
                        >
                          <div className={`h-2 w-full rounded ${opt.previewBar}`} />
                          <div className="flex gap-1">
                            <span
                              className="h-2.5 w-2.5 rounded-full"
                              style={{ backgroundColor: studioSettings.colors.anime }}
                            />
                            <span
                              className="h-2.5 w-2.5 rounded-full"
                              style={{ backgroundColor: studioSettings.colors.cinema }}
                            />
                            <span
                              className="h-2.5 w-2.5 rounded-full"
                              style={{ backgroundColor: studioSettings.colors.manga }}
                            />
                          </div>
                        </div>
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2 font-display text-sm font-bold text-white">
                            <Icon className="h-4 w-4 text-[#38BDF8]" />
                            <span>{opt.title}</span>
                          </div>
                          <p className="mt-1 text-[11.5px] text-[#9DA6C2]">
                            {opt.desc}
                          </p>
                        </div>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Color Palettes & Custom Pickers */}
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h2 className="font-display text-base font-bold text-white">
                      {pt ? "Cores Personalizadas" : "Custom Accent Colors"}
                    </h2>
                    <p className="mt-0.5 text-xs text-[#9DA6C2]">
                      {pt
                        ? "Escolha uma paleta pronta ou personalize cada cor individualmente."
                        : "Pick a curated preset or customize each accent color individually."}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      onUpdateStudioSettings({
                        ...studioSettings,
                        colors: DEFAULT_STUDIO_SETTINGS.colors,
                        surfaceOpacity: DEFAULT_STUDIO_SETTINGS.surfaceOpacity,
                        surfaceBlurPx: DEFAULT_STUDIO_SETTINGS.surfaceBlurPx,
                      })
                    }
                    className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.05] px-2.5 text-xs font-semibold text-[#C5CBE0] hover:text-white"
                  >
                    <RotateCcw className="h-3 w-3" />
                    <span>{pt ? "Cores Padrão" : "Default Colors"}</span>
                  </button>
                </div>

                {/* Curated Presets */}
                <div className="mt-4 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                  {COLOR_THEME_PRESETS.map((preset) => {
                    const isMatch =
                      studioSettings.colors.anime.toLowerCase() ===
                        preset.colors.anime.toLowerCase() &&
                      studioSettings.colors.cinema.toLowerCase() ===
                        preset.colors.cinema.toLowerCase() &&
                      studioSettings.colors.manga.toLowerCase() ===
                        preset.colors.manga.toLowerCase() &&
                      studioSettings.colors.ui.toLowerCase() ===
                        preset.colors.ui.toLowerCase();
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        onClick={() =>
                          onUpdateStudioSettings({
                            ...studioSettings,
                            colors: { ...preset.colors },
                          })
                        }
                        className={`flex cursor-pointer items-center justify-between rounded-xl border px-3 py-2.5 text-left transition-colors ${
                          isMatch
                            ? "border-[#38BDF8] bg-[#38BDF8]/15"
                            : "border-white/10 bg-[#070B16] hover:border-white/25"
                        }`}
                      >
                        <span className="font-display text-xs font-bold text-white">
                          {pt ? preset.namePt : preset.nameEn}
                        </span>
                        <div className="flex items-center gap-1">
                          {Object.values(preset.colors).map((hex, i) => (
                            <span
                              key={i}
                              className="h-4 w-4 rounded-full ring-1 ring-white/25"
                              style={{ backgroundColor: hex }}
                            />
                          ))}
                        </div>
                      </button>
                    );
                  })}
                </div>

                {/* 4 Individual Color Pickers */}
                <div className="mt-4 grid gap-3 sm:grid-cols-2 lg:grid-cols-4">
                  {(
                    [
                      {
                        key: "anime",
                        label: pt ? "Cor Animes / Principal" : "Anime / Primary",
                      },
                      {
                        key: "cinema",
                        label: pt ? "Cor Filmes & Séries" : "Movies & TV",
                      },
                      {
                        key: "manga",
                        label: pt ? "Cor Mangás" : "Manga Accent",
                      },
                      {
                        key: "ui",
                        label: pt ? "Cor Listas & UI" : "Lists & UI",
                      },
                    ] as const
                  ).map((item) => (
                    <label
                      key={item.key}
                      className="flex cursor-pointer items-center justify-between gap-2 rounded-xl border border-white/12 bg-[#070B16] px-3 py-2.5"
                    >
                      <div className="min-w-0">
                        <div className="truncate text-[11px] font-semibold text-[#C5CBE0]">
                          {item.label}
                        </div>
                        <div className="font-mono text-[11px] font-bold uppercase text-white">
                          {studioSettings.colors[item.key]}
                        </div>
                      </div>
                      <input
                        type="color"
                        value={studioSettings.colors[item.key]}
                        onChange={(e) =>
                          onUpdateStudioSettings({
                            ...studioSettings,
                            colors: {
                              ...studioSettings.colors,
                              [item.key]: e.target.value,
                            },
                          })
                        }
                        className="h-8 w-10 cursor-pointer rounded border-0 bg-transparent p-0"
                      />
                    </label>
                  ))}
                </div>
              </div>

              {/* Glass Effects & Living Covers */}
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5 space-y-4">
                <h2 className="font-display text-base font-bold text-white">
                  {pt ? "Efeitos Visuais & Vidro" : "Visual Effects & Glass"}
                </h2>

                <div className="grid gap-4 sm:grid-cols-2">
                  <div>
                    <div className="mb-1.5 flex items-center justify-between text-xs">
                      <span className="font-semibold text-[#C5CBE0]">
                        {pt ? "Opacidade dos painéis" : "Panel opacity"}
                      </span>
                      <span className="font-mono font-bold text-white">
                        {studioSettings.surfaceOpacity}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={45}
                      max={96}
                      value={studioSettings.surfaceOpacity}
                      onChange={(e) =>
                        onUpdateStudioSettings({
                          ...studioSettings,
                          surfaceOpacity: Number(e.target.value),
                        })
                      }
                      className="w-full accent-[#38BDF8]"
                    />
                  </div>

                  <div>
                    <div className="mb-1.5 flex items-center justify-between text-xs">
                      <span className="font-semibold text-[#C5CBE0]">
                        {pt ? "Desfoque de vidro (Blur)" : "Glass blur"}
                      </span>
                      <span className="font-mono font-bold text-white">
                        {studioSettings.surfaceBlurPx}px
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={18}
                      value={studioSettings.surfaceBlurPx}
                      onChange={(e) =>
                        onUpdateStudioSettings({
                          ...studioSettings,
                          surfaceBlurPx: Number(e.target.value),
                        })
                      }
                      className="w-full accent-[#38BDF8]"
                    />
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/10 pt-3">
                  <div>
                    <div className="text-xs font-bold text-white">
                      {pt ? "Capas Vivas Animadas" : "Animated Living Covers"}
                    </div>
                    <div className="text-[11px] text-[#9DA6C2]">
                      {pt
                        ? "Movimento suave nas capas de Animes, Filmes, Séries e Mangás."
                        : "Subtle cinematic motion on posters across all tabs."}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      void onUpdateLibrarySettings({
                        ...librarySettings,
                        livingCoversEnabled: !librarySettings.livingCoversEnabled,
                      })
                    }
                    className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border px-3.5 text-xs font-bold ${
                      librarySettings.livingCoversEnabled
                        ? "border-[#10B981]/50 bg-[#10B981]/18 text-[#6EE7B7]"
                        : "border-white/15 bg-white/[0.05] text-[#C5CBE0]"
                    }`}
                  >
                    <Sparkles className="h-3.5 w-3.5" />
                    <span>
                      {librarySettings.livingCoversEnabled
                        ? pt
                          ? "Ativado"
                          : "Enabled"
                        : pt
                          ? "Desativado"
                          : "Disabled"}
                    </span>
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* ==============================================================
              2. WALLPAPERS (GLOBAL OR PER-TAB, SINGLE OR MULTI SLIDESHOW)
             ============================================================== */}
          {activeTab === "wallpapers" && (
            <div className="space-y-5">
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5 space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <h2 className="font-display text-base font-bold text-white">
                      {pt
                        ? "Papéis de Parede (Global ou por Aba)"
                        : "Wallpapers (Global or Per Tab)"}
                    </h2>
                    <p className="mt-0.5 text-xs text-[#9DA6C2]">
                      {pt
                        ? "Escolha 1 imagem fixa, vários wallpapers em slideshow ou fundo sólido — no app inteiro ou diferente em cada aba."
                        : "Set 1 fixed image, a multi-image slideshow, or a clean solid backdrop — globally or individually per tab."}
                    </p>
                  </div>

                  {currentScopeHasOverride && (
                    <button
                      type="button"
                      onClick={clearTabWallpaperOverride}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[#F59E0B]/40 bg-[#F59E0B]/15 px-3 text-xs font-bold text-[#FDE68A] hover:bg-[#F59E0B]/25"
                    >
                      <RotateCcw className="h-3.5 w-3.5" />
                      <span>
                        {pt ? "Usar Padrão Global nesta Aba" : "Inherit Global"}
                      </span>
                    </button>
                  )}
                </div>

                {/* Scope selector pills */}
                <div className="flex flex-wrap items-center gap-1.5">
                  {wallpaperScopes.map((sc) => {
                    const active = wpScope === sc.id;
                    const hasCustom =
                      sc.id !== "global" &&
                      Boolean(
                        studioSettings.wallpapers.perTab[sc.id as NavSection],
                      );
                    return (
                      <button
                        key={sc.id}
                        type="button"
                        onClick={() => setWpScope(sc.id)}
                        className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-xs font-bold transition-colors ${
                          active
                            ? "bg-[#38BDF8] text-[#060912]"
                            : "border border-white/12 bg-[#070B16] text-[#C5CBE0] hover:text-white"
                        }`}
                      >
                        <Layers className="h-3 w-3" />
                        <span>{sc.label}</span>
                        {hasCustom && (
                          <span
                            className={`h-1.5 w-1.5 rounded-full ${
                              active ? "bg-[#060912]" : "bg-[#10B981]"
                            }`}
                          />
                        )}
                      </button>
                    );
                  })}
                </div>

                {/* Mode selector for selected scope */}
                <div className="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
                  {(
                    [
                      {
                        id: "auto",
                        title: pt ? "Automático Yozora" : "Yozora Auto",
                        desc: pt ? "Catálogo 4K dinâmico" : "Dynamic 4K banners",
                      },
                      {
                        id: "single",
                        title: pt ? "1 Wallpaper Fixo" : "Single Fixed",
                        desc: pt ? "Uma imagem escolhida" : "One fixed image",
                      },
                      {
                        id: "slideshow",
                        title: pt ? "Vários (Slideshow)" : "Multi Slideshow",
                        desc: pt ? "Alterna suas imagens" : "Rotates your images",
                      },
                      {
                        id: "solid",
                        title: pt ? "Fundo Sólido" : "Solid Minimal",
                        desc: pt ? "Limpo sem imagem" : "Clean solid surface",
                      },
                    ] as Array<{
                      id: WallpaperMode;
                      title: string;
                      desc: string;
                    }>
                  ).map((m) => {
                    const active = currentRule.mode === m.id;
                    return (
                      <button
                        key={m.id}
                        type="button"
                        onClick={() =>
                          updateRuleForScope({
                            ...currentRule,
                            mode: m.id,
                          })
                        }
                        className={`cursor-pointer rounded-xl border p-3 text-left transition-colors ${
                          active
                            ? "border-[#10B981] bg-[#10B981]/15"
                            : "border-white/12 bg-[#070B16] hover:border-white/25"
                        }`}
                      >
                        <div className="font-display text-xs font-bold text-white">
                          {m.title}
                        </div>
                        <div className="mt-0.5 text-[11px] text-[#9DA6C2]">
                          {m.desc}
                        </div>
                      </button>
                    );
                  })}
                </div>

                {/* Custom image picker controls (shown when single or slideshow) */}
                {(currentRule.mode === "single" ||
                  currentRule.mode === "slideshow") && (
                  <div className="space-y-3 rounded-xl border border-white/12 bg-[#070B16] p-4">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        onClick={() => void handlePickSingleWallpaper()}
                        className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-[#38BDF8] px-3.5 text-xs font-bold text-[#060912] hover:brightness-110"
                      >
                        <ImageIcon className="h-3.5 w-3.5" />
                        <span>
                          {pt ? "Escolher 1 Imagem do PC" : "Pick 1 Image"}
                        </span>
                      </button>
                      <button
                        type="button"
                        onClick={() => void handlePickMultipleWallpapers()}
                        className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg bg-[#10B981] px-3.5 text-xs font-bold text-[#06120E] hover:brightness-110"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        <span>
                          {pt
                            ? "Adicionar Vários Wallpapers"
                            : "Add Multiple Wallpapers"}
                        </span>
                      </button>

                      {currentRule.mode === "slideshow" && (
                        <div className="ml-auto flex items-center gap-2 text-xs">
                          <span className="text-[#9DA6C2]">
                            {pt ? "Trocar a cada:" : "Interval:"}
                          </span>
                          <select
                            value={currentRule.intervalSec}
                            onChange={(e) =>
                              updateRuleForScope({
                                ...currentRule,
                                intervalSec: Number(e.target.value),
                              })
                            }
                            className="h-8 rounded-lg border border-white/15 bg-[#0B1020] px-2 text-xs font-bold text-white"
                          >
                            <option value={8}>8s</option>
                            <option value={15}>15s</option>
                            <option value={30}>30s</option>
                            <option value={60}>60s</option>
                            <option value={120}>2 min</option>
                          </select>
                        </div>
                      )}
                    </div>

                    {/* Optional URL input */}
                    <div className="flex items-center gap-2">
                      <input
                        type="text"
                        value={wpUrlInput}
                        onChange={(e) => setWpUrlInput(e.target.value)}
                        placeholder={
                          pt
                            ? "Ou cole URL de uma imagem (https://...) e clique em Adicionar"
                            : "Or paste an image URL (https://...) and click Add"
                        }
                        className="h-8 flex-1 rounded-lg border border-white/15 bg-[#0B1020] px-3 text-xs text-white placeholder-[#7C85A0]"
                      />
                      <button
                        type="button"
                        onClick={handleAddWallpaperUrl}
                        className="h-8 cursor-pointer rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-bold text-white hover:border-[#38BDF8]"
                      >
                        {pt ? "Adicionar URL" : "Add URL"}
                      </button>
                    </div>

                    {/* Selected Wallpapers Preview Grid */}
                    {currentRule.images.length === 0 ? (
                      <p className="py-3 text-center text-xs text-[#858EA8]">
                        {pt
                          ? "Nenhuma imagem selecionada ainda para este escopo. Escolha uma ou mais imagens acima."
                          : "No images selected for this scope yet. Choose one or more images above."}
                      </p>
                    ) : (
                      <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-3 lg:grid-cols-4">
                        {currentRule.images.map((imgPath, idx) => (
                          <div
                            key={`${imgPath}-${idx}`}
                            className="group relative aspect-video overflow-hidden rounded-lg border border-white/15 bg-[#0B1020]"
                          >
                            <img
                              src={toLocalFileUrl(imgPath)}
                              alt=""
                              className="h-full w-full object-cover"
                            />
                            <button
                              type="button"
                              onClick={() => handleRemoveWallpaperAt(idx)}
                              title={pt ? "Remover wallpaper" : "Remove wallpaper"}
                              className="absolute top-1.5 right-1.5 flex h-6 w-6 cursor-pointer items-center justify-center rounded-md bg-black/75 text-red-300 opacity-0 transition-opacity group-hover:opacity-100 hover:bg-red-500 hover:text-white"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                            <div className="absolute inset-x-0 bottom-0 truncate bg-black/65 px-2 py-0.5 font-mono text-[9.5px] text-white">
                              {imgPath.split(/[/\\]/).pop()}
                            </div>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                )}

                {/* Global Wallpaper Sliders */}
                <div className="grid gap-4 border-t border-white/10 pt-4 sm:grid-cols-2">
                  <div>
                    <div className="mb-1.5 flex items-center justify-between text-xs">
                      <span className="font-semibold text-[#C5CBE0]">
                        {pt ? "Intensidade do Wallpaper" : "Wallpaper intensity"}
                      </span>
                      <span className="font-mono font-bold text-white">
                        {studioSettings.wallpapers.opacity}%
                      </span>
                    </div>
                    <input
                      type="range"
                      min={20}
                      max={100}
                      value={studioSettings.wallpapers.opacity}
                      onChange={(e) =>
                        onUpdateStudioSettings({
                          ...studioSettings,
                          wallpapers: {
                            ...studioSettings.wallpapers,
                            opacity: Number(e.target.value),
                          },
                        })
                      }
                      className="w-full accent-[#10B981]"
                    />
                  </div>

                  <div>
                    <div className="mb-1.5 flex items-center justify-between text-xs">
                      <span className="font-semibold text-[#C5CBE0]">
                        {pt ? "Desfoque do Wallpaper" : "Wallpaper blur"}
                      </span>
                      <span className="font-mono font-bold text-white">
                        {studioSettings.wallpapers.blurPx}px
                      </span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={16}
                      value={studioSettings.wallpapers.blurPx}
                      onChange={(e) =>
                        onUpdateStudioSettings({
                          ...studioSettings,
                          wallpapers: {
                            ...studioSettings.wallpapers,
                            blurPx: Number(e.target.value),
                          },
                        })
                      }
                      className="w-full accent-[#10B981]"
                    />
                  </div>
                </div>

                <div className="flex items-center justify-between border-t border-white/10 pt-3">
                  <div>
                    <div className="text-xs font-bold text-white">
                      {pt
                        ? "Partículas de ambiente (Pétalas Sakura / Brasas)"
                        : "Ambient particles (Sakura petals / Embers)"}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      onUpdateStudioSettings({
                        ...studioSettings,
                        wallpapers: {
                          ...studioSettings.wallpapers,
                          particlesEnabled:
                            !studioSettings.wallpapers.particlesEnabled,
                        },
                      })
                    }
                    className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-3 text-xs font-bold ${
                      studioSettings.wallpapers.particlesEnabled
                        ? "border-[#10B981]/50 bg-[#10B981]/18 text-[#6EE7B7]"
                        : "border-white/15 bg-white/[0.05] text-[#C5CBE0]"
                    }`}
                  >
                    {studioSettings.wallpapers.particlesEnabled
                      ? pt
                        ? "Ativado"
                        : "Enabled"
                      : pt
                        ? "Desativado"
                        : "Disabled"}
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* ==============================================================
              3. NOTIFICATIONS & CUSTOM DOWNLOAD SOUND
             ============================================================== */}
          {activeTab === "notifications" && (
            <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5 space-y-5">
              <div>
                <h2 className="font-display text-base font-bold text-white">
                  {pt
                    ? "Notificações e Som ao Concluir Downloads"
                    : "Download Completion Notifications & Sound"}
                </h2>
                <p className="mt-0.5 text-xs text-[#9DA6C2]">
                  {pt
                    ? "Receba alerta visual e sonoro assim que qualquer Anime, Filme, Série ou Mangá CBZ terminar de baixar — com som integrado ou qualquer áudio do seu PC."
                    : "Get visual and audio alerts as soon as any Anime, Movie, Series, or Manga CBZ finishes downloading — with built-in tones or any custom audio file."}
                </p>
              </div>

              <div className="grid gap-3 sm:grid-cols-2">
                <button
                  type="button"
                  onClick={() =>
                    onUpdateStudioSettings({
                      ...studioSettings,
                      notifications: {
                        ...studioSettings.notifications,
                        visualEnabled:
                          !studioSettings.notifications.visualEnabled,
                      },
                    })
                  }
                  className={`flex cursor-pointer items-center justify-between rounded-xl border p-3.5 text-left ${
                    studioSettings.notifications.visualEnabled
                      ? "border-[#10B981]/50 bg-[#10B981]/12"
                      : "border-white/12 bg-[#070B16]"
                  }`}
                >
                  <div className="flex items-center gap-2.5">
                    <Bell className="h-4 w-4 text-[#38BDF8]" />
                    <div>
                      <div className="text-xs font-bold text-white">
                        {pt ? "Notificação Visual (Banner)" : "Visual Toast Banner"}
                      </div>
                      <div className="text-[11px] text-[#9DA6C2]">
                        {pt ? "Aviso na tela ao terminar" : "On-screen alert"}
                      </div>
                    </div>
                  </div>
                  <span className="font-mono text-xs font-bold text-[#6EE7B7]">
                    {studioSettings.notifications.visualEnabled ? "ON" : "OFF"}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() =>
                    onUpdateStudioSettings({
                      ...studioSettings,
                      notifications: {
                        ...studioSettings.notifications,
                        soundEnabled: !studioSettings.notifications.soundEnabled,
                      },
                    })
                  }
                  className={`flex cursor-pointer items-center justify-between rounded-xl border p-3.5 text-left ${
                    studioSettings.notifications.soundEnabled
                      ? "border-[#10B981]/50 bg-[#10B981]/12"
                      : "border-white/12 bg-[#070B16]"
                  }`}
                >
                  <div className="flex items-center gap-2.5">
                    <Volume2 className="h-4 w-4 text-[#10B981]" />
                    <div>
                      <div className="text-xs font-bold text-white">
                        {pt ? "Som de Conclusão" : "Completion Sound"}
                      </div>
                      <div className="text-[11px] text-[#9DA6C2]">
                        {pt ? "Toca áudio ao finalizar" : "Plays audio when done"}
                      </div>
                    </div>
                  </div>
                  <span className="font-mono text-xs font-bold text-[#6EE7B7]">
                    {studioSettings.notifications.soundEnabled ? "ON" : "OFF"}
                  </span>
                </button>
              </div>

              {/* Sound Preset Picker */}
              <div className="space-y-2.5">
                <div className="text-xs font-bold text-white">
                  {pt ? "Escolher Toque / Áudio" : "Choose Notification Sound"}
                </div>
                <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                  {(
                    [
                      {
                        id: "chime",
                        label: pt ? "Sino Suave (Padrão)" : "Soft Chime (Default)",
                      },
                      {
                        id: "anime_sparkle",
                        label: pt ? "Cristal Anime" : "Anime Sparkle",
                      },
                      {
                        id: "triumph",
                        label: pt ? "Acorde Conquista" : "Victory Chord",
                      },
                      {
                        id: "minimal_ping",
                        label: pt ? "Ping Minimalista" : "Minimal Ping",
                      },
                      {
                        id: "custom",
                        label: pt
                          ? "Áudio Personalizado (.mp3/.wav)"
                          : "Custom Audio (.mp3/.wav)",
                      },
                    ] as Array<{ id: BuiltinSoundPreset; label: string }>
                  ).map((snd) => {
                    const active =
                      studioSettings.notifications.soundPreset === snd.id;
                    return (
                      <button
                        key={snd.id}
                        type="button"
                        onClick={() => {
                          onUpdateStudioSettings({
                            ...studioSettings,
                            notifications: {
                              ...studioSettings.notifications,
                              soundPreset: snd.id,
                            },
                          });
                          if (snd.id !== "custom") {
                            void playDownloadNotificationSound({
                              preset: snd.id,
                              volumePct: studioSettings.notifications.volume,
                            });
                          }
                        }}
                        className={`flex cursor-pointer items-center justify-between rounded-xl border px-3 py-2.5 text-left text-xs font-bold transition-colors ${
                          active
                            ? "border-[#38BDF8] bg-[#38BDF8]/18 text-white"
                            : "border-white/12 bg-[#070B16] text-[#C5CBE0] hover:border-white/25"
                        }`}
                      >
                        <span className="truncate">{snd.label}</span>
                        <Play className="h-3.5 w-3.5 shrink-0 text-[#38BDF8]" />
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* Custom Audio File Picker */}
              <div className="rounded-xl border border-white/12 bg-[#070B16] p-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <Music className="h-4 w-4 text-[#F59E0B]" />
                    <span className="text-xs font-bold text-white">
                      {pt
                        ? "Seu Arquivo de Áudio Personalizado"
                        : "Your Custom Audio File"}
                    </span>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void handlePickCustomAudio()}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-[#F59E0B] px-3 text-xs font-bold text-[#090B12] hover:brightness-110"
                    >
                      <FolderOpen className="h-3.5 w-3.5" />
                      <span>
                        {pt ? "Escolher Áudio do PC" : "Choose Audio File"}
                      </span>
                    </button>
                    {studioSettings.notifications.customAudioPath && (
                      <button
                        type="button"
                        onClick={() =>
                          onUpdateStudioSettings({
                            ...studioSettings,
                            notifications: {
                              ...studioSettings.notifications,
                              soundPreset: "chime",
                              customAudioPath: null,
                            },
                          })
                        }
                        className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/15 text-[#858EA8] hover:border-red-400 hover:text-red-400"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>
                </div>
                <div className="truncate font-mono text-[11px] text-[#9DA6C2]">
                  {studioSettings.notifications.customAudioPath ||
                    (pt
                      ? "Nenhum áudio personalizado selecionado (suporta MP3, WAV, OGG, FLAC, M4A)."
                      : "No custom audio selected (supports MP3, WAV, OGG, FLAC, M4A).")}
                </div>
              </div>

              {/* Volume Slider + Test Button */}
              <div className="flex flex-wrap items-center gap-4 border-t border-white/10 pt-4">
                <div className="min-w-[200px] flex-1">
                  <div className="mb-1 flex items-center justify-between text-xs">
                    <span className="font-semibold text-[#C5CBE0]">
                      {pt ? "Volume do Alerta" : "Alert Volume"}
                    </span>
                    <span className="font-mono font-bold text-white">
                      {studioSettings.notifications.volume}%
                    </span>
                  </div>
                  <input
                    type="range"
                    min={0}
                    max={100}
                    value={studioSettings.notifications.volume}
                    onChange={(e) =>
                      onUpdateStudioSettings({
                        ...studioSettings,
                        notifications: {
                          ...studioSettings.notifications,
                          volume: Number(e.target.value),
                        },
                      })
                    }
                    className="w-full accent-[#10B981]"
                  />
                </div>

                <button
                  type="button"
                  onClick={() => {
                    void playDownloadNotificationSound({
                      preset: studioSettings.notifications.soundPreset,
                      customAudioPath:
                        studioSettings.notifications.customAudioPath,
                      volumePct: studioSettings.notifications.volume,
                    });
                    onToast(
                      pt
                        ? "Download concluído! (Teste)"
                        : "Download completed! (Test)",
                      pt
                        ? "É assim que o Yozora avisa quando um download termina."
                        : "This is how Yozora notifies you when a download finishes.",
                      "success",
                    );
                  }}
                  className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl bg-gradient-to-r from-[#10B981] to-[#34D399] px-4 font-display text-xs font-bold text-[#06120E] hover:brightness-110"
                >
                  <Volume2 className="h-4 w-4" />
                  <span>{pt ? "Testar Notificação e Som" : "Test Sound & Alert"}</span>
                </button>
              </div>
            </div>
          )}

          {/* ==============================================================
              4. FOLDERS, STORAGE, LANGUAGE & COVER CACHE
             ============================================================== */}
          {activeTab === "storage" && (
            <div className="space-y-5">
              {/* 3 Dedicated Download Folders */}
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5 space-y-3">
                <div>
                  <h2 className="font-display text-base font-bold text-white">
                    {pt ? "Pastas de Download por Tipo de Mídia" : "Download Folders by Media Type"}
                  </h2>
                  <p className="mt-0.5 text-xs text-[#9DA6C2]">
                    {pt
                      ? "Defina pastas separadas para Animes, Filmes & Séries e Mangás (.CBZ Offline)."
                      : "Configure dedicated folders for Anime, Movies & Series, and Offline Manga (.CBZ)."}
                  </p>
                </div>

                {[
                  {
                    label: pt ? "Pasta de Animes" : "Anime Folder",
                    path: mediaDirs.animeDir,
                    icon: Tv,
                    color: "text-[#FF2E63]",
                    onChoose: onChooseAnimeFolder,
                  },
                  {
                    label: pt ? "Pasta de Filmes & Séries" : "Movies & Series Folder",
                    path: mediaDirs.cinemaDir,
                    icon: Film,
                    color: "text-[#F59E0B]",
                    onChoose: onChooseCinemaFolder,
                  },
                  {
                    label: pt ? "Pasta de Mangás (.CBZ Offline)" : "Manga Folder (.CBZ Offline)",
                    path: mediaDirs.mangaDir,
                    icon: BookOpen,
                    color: "text-[#10B981]",
                    onChoose: onChooseMangaFolder,
                  },
                ].map((row) => {
                  const Icon = row.icon;
                  return (
                    <div
                      key={row.label}
                      className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-white/10 bg-[#070B16] p-3.5"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2 text-xs font-bold text-white">
                          <Icon className={`h-4 w-4 ${row.color}`} />
                          <span>{row.label}</span>
                        </div>
                        <div className="mt-1 truncate font-mono text-[11px] text-[#9DA6C2]">
                          {row.path || (pt ? "Pasta padrão do sistema" : "System default")}
                        </div>
                      </div>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={row.onChoose}
                          className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-[#38BDF8] px-3 text-xs font-bold text-[#060912] hover:brightness-110"
                        >
                          <FolderOpen className="h-3.5 w-3.5" />
                          <span>{pt ? "Escolher Pasta" : "Choose Folder"}</span>
                        </button>
                        {row.path && (
                          <button
                            type="button"
                            onClick={() => void api.openFolderInExplorer(row.path)}
                            className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-white/15 bg-white/[0.05] px-2.5 text-xs font-semibold text-[#C5CBE0] hover:text-white"
                          >
                            <ExternalLink className="h-3.5 w-3.5" />
                            <span>{pt ? "Abrir" : "Open"}</span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>

              {/* Language & Auto-Save */}
              <div className="grid gap-4 sm:grid-cols-2">
                <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5">
                  <div className="flex items-center gap-2 font-display text-sm font-bold text-white">
                    <Globe className="h-4 w-4 text-[#38BDF8]" />
                    <span>{pt ? "Idioma do Programa & Downloads" : "App & Download Language"}</span>
                  </div>
                  <p className="mt-1 text-xs text-[#9DA6C2]">
                    {pt
                      ? "Em Inglês, o app traduz toda a interface e prioriza dublagens/legendas em Inglês."
                      : "In English, the full UI switches to English and downloads prioritize EN Dub/Sub."}
                  </p>
                  <div className="mt-3 flex gap-2">
                    <button
                      type="button"
                      onClick={() => onChangeLang("pt-BR")}
                      className={`h-9 flex-1 cursor-pointer rounded-xl text-xs font-bold ${
                        lang === "pt-BR"
                          ? "bg-[#FF2E63] text-white"
                          : "border border-white/15 bg-[#070B16] text-[#C5CBE0]"
                      }`}
                    >
                      Português (BR)
                    </button>
                    <button
                      type="button"
                      onClick={() => onChangeLang("en")}
                      className={`h-9 flex-1 cursor-pointer rounded-xl text-xs font-bold ${
                        lang === "en"
                          ? "bg-[#38BDF8] text-[#060912]"
                          : "border border-white/15 bg-[#070B16] text-[#C5CBE0]"
                      }`}
                    >
                      English (US)
                    </button>
                  </div>
                </div>

                {/* Local Disk Cover Cache */}
                <div className="rounded-2xl border border-[#10B981]/25 bg-[#0B1418]/85 p-5">
                  <div className="flex items-center gap-2 font-display text-sm font-bold text-white">
                    <Database className="h-4 w-4 text-[#10B981]" />
                    <span>
                      {pt ? "Cache Permanente de Capas" : "Permanent Disk Cover Cache"}
                    </span>
                  </div>
                  {coverCacheStats && (
                    <div className="mt-2 font-mono text-xs text-[#6EE7B7]">
                      {coverCacheStats.cachedFiles.toLocaleString(
                        pt ? "pt-BR" : "en-US",
                      )}{" "}
                      {pt ? "capas" : "covers"} ·{" "}
                      {formatBytes(coverCacheStats.totalBytes)}
                    </div>
                  )}
                  <div className="mt-3 flex flex-wrap gap-2">
                    {coverCacheStats && (
                      <button
                        type="button"
                        onClick={() =>
                          void api.openFolderInExplorer(coverCacheStats.cacheDir)
                        }
                        className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-semibold text-white hover:border-[#10B981]"
                      >
                        <FolderOpen className="h-3.5 w-3.5 text-[#10B981]" />
                        <span>{pt ? "Abrir Pasta" : "Open Folder"}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      disabled={clearingCoverCache}
                      onClick={() => void handleClearCoverCache()}
                      className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.05] px-3 text-xs font-semibold text-[#C5CBE0] hover:border-red-400 hover:text-red-300"
                    >
                      {clearingCoverCache ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      <span>{pt ? "Limpar Cache" : "Clear Cache"}</span>
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* ==============================================================
              5. CLOUD SYNC, MIHON (.TACHIBK) & LOCAL BACKUPS
             ============================================================== */}
          {activeTab === "player" && <PlayerSettingsTab lang={lang} onToast={onToast} />}

          {activeTab === "system" && (
            <SystemSettingsTab
              lang={lang}
              onToast={onToast}
              onCheckUpdate={onCheckUpdate ?? (async () => {})}
              onOpenFeedback={onOpenFeedback ?? (() => {})}
            />
          )}

          {activeTab === "translation" && (
            <TranslationSettingsTab
              lang={lang}
              librarySettings={librarySettings}
              onUpdateLibrarySettings={onUpdateLibrarySettings}
              onToast={onToast}
            />
          )}

          {activeTab === "cloud" && (
            <div className="space-y-5">
              {/* Mihon Importer + Local File Backup */}
              <div className="grid gap-4 lg:grid-cols-2">
                <div className="rounded-2xl border border-[#10B981]/30 bg-[#0B1518]/80 p-5">
                  <div className="flex items-center gap-2">
                    <BookOpen className="h-5 w-5 text-[#10B981]" />
                    <h2 className="font-display text-sm font-bold text-white">
                      {pt
                        ? "Importar Backup Mihon / Tachiyomi (.tachibk)"
                        : "Import Mihon / Tachiyomi Backup (.tachibk)"}
                    </h2>
                  </div>
                  <p className="mt-1.5 text-xs text-[#C5CBE0]">
                    {pt
                      ? "Preserva favoritos, categorias e histórico completo de capítulos lidos."
                      : "Preserves favorites, categories, and full read chapter history."}
                  </p>
                  <label className="mt-3 flex cursor-pointer items-center gap-2 text-xs text-[#E2E6F3]">
                    <input
                      type="checkbox"
                      checked={mihonOnlyFavs}
                      onChange={(e) => setMihonOnlyFavs(e.target.checked)}
                      className="h-4 w-4 accent-[#10B981]"
                    />
                    <span>
                      {pt ? "Somente Favoritos (recomendado)" : "Favorites only (recommended)"}
                    </span>
                  </label>
                  <div className="mt-3 flex flex-wrap gap-2">
                    <button
                      type="button"
                      disabled={importingMihon}
                      onClick={() => void handleImportMihon()}
                      className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl bg-[#10B981] px-3.5 text-xs font-bold text-[#06120E] hover:brightness-110 disabled:opacity-50"
                    >
                      {importingMihon ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Upload className="h-3.5 w-3.5" />
                      )}
                      <span>{pt ? "Selecionar .tachibk" : "Choose .tachibk"}</span>
                    </button>
                    <button
                      type="button"
                      disabled={repairingCovers}
                      onClick={() => void handleRepairLibraryCovers()}
                      className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border border-[#10B981]/40 bg-[#10B981]/12 px-3 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/22 disabled:opacity-50"
                    >
                      {repairingCovers ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <ImageIcon className="h-3.5 w-3.5" />
                      )}
                      <span>{pt ? "Reparar Capas HD" : "Repair HD Covers"}</span>
                    </button>
                  </div>
                </div>

                <div className="rounded-2xl border border-[#38BDF8]/30 bg-[#0B1222]/80 p-5">
                  <div className="flex items-center gap-2">
                    <HardDrive className="h-5 w-5 text-[#38BDF8]" />
                    <h2 className="font-display text-sm font-bold text-white">
                      {pt ? "Backup Local em Arquivo" : "Local File Backup"}
                    </h2>
                  </div>
                  <p className="mt-1.5 text-xs text-[#C5CBE0]">
                    {pt
                      ? "Exporte e restaure favoritos, listas e capítulos/episódios após formatar o PC."
                      : "Export and restore favorites, lists, and read/watched progress anytime."}
                  </p>
                  <div className="mt-4 flex flex-wrap gap-2">
                    <button
                      type="button"
                      disabled={exportingLocal}
                      onClick={() => void handleExportLocalFile()}
                      className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl bg-[#38BDF8] px-3.5 text-xs font-bold text-[#060912] hover:brightness-110"
                    >
                      {exportingLocal ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <CloudUpload className="h-3.5 w-3.5" />
                      )}
                      <span>{pt ? "Exportar (.json.gz)" : "Export (.json.gz)"}</span>
                    </button>
                    <button
                      type="button"
                      disabled={restoringLocal}
                      onClick={() => void handleRestoreLocalFile()}
                      className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-xl border border-white/15 bg-white/[0.06] px-3.5 text-xs font-bold text-white hover:border-[#38BDF8]"
                    >
                      {restoringLocal ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <CloudDownload className="h-3.5 w-3.5" />
                      )}
                      <span>{pt ? "Restaurar de Arquivo" : "Restore File"}</span>
                    </button>
                  </div>
                </div>
              </div>

              {/* Auto-detected local cloud sync folders */}
              {localCloudFolders.length > 0 && (
                <div className="rounded-2xl border border-[#F59E0B]/30 bg-[#14110B]/70 p-4">
                  <h3 className="font-display text-xs font-bold text-[#FDE68A]">
                    {pt
                      ? "Pastas de Nuvem Detectadas no PC (1 Clique)"
                      : "Detected Local Cloud Folders (1 Click)"}
                  </h3>
                  <div className="mt-2.5 grid gap-2 sm:grid-cols-2">
                    {localCloudFolders.map((f) => (
                      <div
                        key={f.path}
                        className="flex items-center justify-between gap-2 rounded-xl border border-white/12 bg-[#0B0F1A] p-2.5"
                      >
                        <div className="min-w-0">
                          <div className="truncate text-xs font-bold text-white">
                            {f.label} ·{" "}
                            <span className="text-[#6EE7B7]">{f.freeTier}</span>
                          </div>
                          <div className="truncate font-mono text-[10px] text-[#858EA8]">
                            {f.path}
                          </div>
                        </div>
                        <button
                          type="button"
                          disabled={connectingCloud}
                          onClick={() => void handleQuickConnectLocalCloud(f)}
                          className="shrink-0 cursor-pointer rounded-lg bg-[#F59E0B] px-2.5 py-1 text-xs font-bold text-[#090B12]"
                        >
                          {pt ? "Conectar" : "Connect"}
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}

              {/* Connected Accounts */}
              <div className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <h3 className="font-display text-sm font-bold text-white">
                    {pt
                      ? "Contas em Nuvem Conectadas (Sync Automático)"
                      : "Connected Cloud Accounts (Auto-Sync)"}
                  </h3>
                  {cloudAccounts.length > 0 && (
                    <span className="inline-flex items-center gap-1 rounded-lg border border-[#10B981]/40 bg-[#10B981]/15 px-2.5 py-0.5 text-[11px] font-bold text-[#6EE7B7]">
                      <CheckCircle2 className="h-3 w-3" />
                      <span>{pt ? "Ativo" : "Active"}</span>
                    </span>
                  )}
                </div>

                {cloudActionError && (() => {
                  const activateUrl = extractConsoleUrl(cloudActionError);
                  return (
                    <div className="mt-3 flex items-start gap-2.5 rounded-xl border border-[#F59E0B]/50 bg-[#F59E0B]/12 p-3 text-xs text-[#FEF3C7]">
                      <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-[#FBBF24]" />
                      <div className="min-w-0 flex-1 space-y-2">
                        <p className="break-words text-[11.5px]">
                          {cloudActionError}
                        </p>
                        {activateUrl && (
                          <button
                            type="button"
                            onClick={() => void api.openExternalLink(activateUrl)}
                            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[#F59E0B] px-3 py-1.5 text-[11px] font-extrabold text-[#0A0D16] hover:brightness-110"
                          >
                            <ExternalLink className="h-3.5 w-3.5" />
                            <span>
                              {pt
                                ? "Ativar Google Drive API (1 clique)"
                                : "Enable Google Drive API (1 click)"}
                            </span>
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })()}

                {cloudAccounts.length === 0 ? (
                  <p className="mt-3 text-xs text-[#858EA8]">
                    {pt
                      ? "Nenhuma conta conectada ainda. Conecte uma abaixo."
                      : "No cloud accounts connected yet. Connect one below."}
                  </p>
                ) : (
                  <div className="mt-3 space-y-2.5">
                    {cloudAccounts.map((acc) => {
                      const q = quotas[acc.id];
                      const free = q?.freeBytes ?? acc.lastFreeBytes ?? null;
                      const total = q?.totalBytes ?? acc.lastTotalBytes ?? null;
                      const busy = busyAccountId === acc.id;
                      return (
                        <div
                          key={acc.id}
                          className="rounded-xl border border-white/12 bg-[#070B16] p-3.5"
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="min-w-0">
                              <div className="flex items-center gap-2 text-xs font-bold text-white">
                                <Cloud className="h-3.5 w-3.5 text-[#38BDF8]" />
                                <span>{acc.displayName}</span>
                                <span className="rounded bg-white/10 px-1.5 py-0.5 font-mono text-[10px] uppercase text-[#C5CBE0]">
                                  {acc.provider}
                                </span>
                                {acc.accountEmail && (
                                  <span className="font-normal text-[#9DA6C2]">
                                    ({acc.accountEmail})
                                  </span>
                                )}
                              </div>
                              {free !== null && total !== null && total > 0 && (
                                <div className="mt-1 text-[11px] text-[#6EE7B7]">
                                  {formatBytes(free)}{" "}
                                  {pt ? "livres de" : "free of"}{" "}
                                  {formatBytes(total)}
                                </div>
                              )}
                            </div>

                            <div className="flex flex-wrap items-center gap-1.5">
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => void handleCheckQuota(acc)}
                                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-white/15 bg-white/[0.06] px-2.5 text-xs font-semibold text-white hover:border-[#38BDF8]"
                              >
                                {busy ? (
                                  <Loader2 className="h-3 w-3 animate-spin" />
                                ) : (
                                  <ShieldCheck className="h-3 w-3 text-[#10B981]" />
                                )}
                                <span>{pt ? "Espaço" : "Quota"}</span>
                              </button>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => void handleCloudUpload(acc)}
                                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg bg-[#10B981] px-2.5 text-xs font-bold text-[#06120E]"
                              >
                                <CloudUpload className="h-3 w-3" />
                                <span>{pt ? "Sincronizar" : "Sync"}</span>
                              </button>
                              <button
                                type="button"
                                disabled={busy}
                                onClick={() => void handleCloudRestore(acc)}
                                className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg bg-[#38BDF8] px-2.5 text-xs font-bold text-[#060912]"
                              >
                                <CloudDownload className="h-3 w-3" />
                                <span>{pt ? "Restaurar" : "Restore"}</span>
                              </button>
                              <button
                                type="button"
                                onClick={async () => {
                                  await api.cloudRemoveAccount(acc.id);
                                  await onRefreshLibraryState();
                                }}
                                title={pt ? "Desconectar" : "Disconnect"}
                                className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-white/10 text-[#858EA8] hover:border-red-400 hover:text-red-400"
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </div>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Add New Cloud Account Form */}
              {(() => {
                const selectedProv = providers.find((p) => p.id === addProvider);
                return (
                  <form
                    onSubmit={handleAddCloudAccount}
                    className="rounded-2xl border border-white/12 bg-[#0B1020]/85 p-5 space-y-4"
                  >
                    <h3 className="font-display text-sm font-bold text-white">
                      {pt ? "Conectar Novo Serviço em Nuvem" : "Connect New Cloud Service"}
                    </h3>
                    <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                      {providers.map((p) => {
                        const active = addProvider === p.id;
                        return (
                          <button
                            key={p.id}
                            type="button"
                            onClick={() => {
                              setAddProvider(p.id);
                              setCloudConnectError(null);
                            }}
                            className={`cursor-pointer rounded-xl border p-2.5 text-left transition-colors ${
                              active
                                ? "border-[#38BDF8] bg-[#38BDF8]/15"
                                : "border-white/10 bg-[#070B16] hover:border-white/25"
                            }`}
                          >
                            <div className="flex items-center justify-between gap-1">
                              <span className="truncate font-display text-xs font-bold text-white">
                                {p.name.split(" (")[0]}
                              </span>
                              <span className="rounded bg-[#10B981]/20 px-1.5 py-0.5 font-mono text-[9.5px] font-bold text-[#6EE7B7]">
                                {p.freeTier}
                              </span>
                            </div>
                            <div className="mt-1 text-[10px] font-semibold text-[#7DD3FC]">
                              {pt ? p.needsApiPt : p.needsApiEn}
                            </div>
                          </button>
                        );
                      })}
                    </div>

                    {selectedProv && (
                      <div className="rounded-xl border border-white/10 bg-[#070B16] p-3 text-[11px] text-[#C5CBE0]">
                        <div className="mb-1 flex items-center justify-between gap-2">
                          <span className="flex items-center gap-1.5 font-bold text-white">
                            <KeyRound className="h-3.5 w-3.5 text-[#38BDF8]" />
                            {selectedProv.name}
                          </span>
                          {selectedProv.setupUrl && (
                            <button
                              type="button"
                              onClick={() =>
                                void api.openExternalLink(selectedProv.setupUrl!)
                              }
                              className="inline-flex cursor-pointer items-center gap-1 rounded-md bg-[#38BDF8]/18 px-2 py-0.5 text-[10.5px] font-bold text-[#BAE6FD]"
                            >
                              <ExternalLink className="h-3 w-3" />
                              <span>{pt ? "Painel" : "Console"}</span>
                            </button>
                          )}
                        </div>
                        <ul className="space-y-0.5">
                          {(pt
                            ? selectedProv.setupStepsPt
                            : selectedProv.setupStepsEn
                          ).map((st, idx) => (
                            <li key={idx}>• {st}</li>
                          ))}
                        </ul>
                      </div>
                    )}

                    <div className="grid gap-3 sm:grid-cols-2">
                      <input
                        type="text"
                        value={addDisplayName}
                        onChange={(e) => setAddDisplayName(e.target.value)}
                        placeholder={pt ? "Apelido da conta..." : "Account label..."}
                        className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                      />

                      {(addProvider === "google_drive" ||
                        addProvider === "onedrive" ||
                        addProvider === "dropbox") && (
                        <>
                          <input
                            type="text"
                            value={addClientId}
                            onChange={(e) => setAddClientId(e.target.value)}
                            placeholder="OAuth Client ID..."
                            className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                          />
                          <input
                            type="password"
                            value={addClientSecret}
                            onChange={(e) => setAddClientSecret(e.target.value)}
                            placeholder={
                              addProvider === "google_drive"
                                ? "Client Secret (GOCSPX-...)"
                                : "Client Secret (optional)"
                            }
                            className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                          />
                        </>
                      )}

                      {addProvider === "webdav" && (
                        <>
                          <input
                            type="text"
                            value={addWebdavUrl}
                            onChange={(e) => setAddWebdavUrl(e.target.value)}
                            placeholder="https://app.koofr.net/dav/Koofr/Yozora"
                            className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                          />
                          <input
                            type="text"
                            value={addUsername}
                            onChange={(e) => setAddUsername(e.target.value)}
                            placeholder={pt ? "E-mail / Usuário" : "Email / Username"}
                            className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                          />
                          <input
                            type="password"
                            value={addPassword}
                            onChange={(e) => setAddPassword(e.target.value)}
                            placeholder={pt ? "Senha de App" : "App Password"}
                            className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                          />
                        </>
                      )}

                      {(addProvider === "pcloud" || addProvider === "yandex") && (
                        <input
                          type="password"
                          value={addAccessToken}
                          onChange={(e) => setAddAccessToken(e.target.value)}
                          placeholder="OAuth Access Token..."
                          className="h-9 rounded-lg border border-white/15 bg-[#070B16] px-3 text-xs text-white"
                        />
                      )}

                      {(addProvider === "local_cloud" ||
                        addProvider === "terabox" ||
                        addProvider === "google_drive" ||
                        addProvider === "onedrive" ||
                        addProvider === "dropbox") && (
                        <div className="flex items-center gap-2 sm:col-span-2">
                          <input
                            type="text"
                            value={addLocalPath}
                            onChange={(e) => setAddLocalPath(e.target.value)}
                            placeholder={
                              pt
                                ? "Pasta local sincronizada (Google Drive / OneDrive / TeraBox)..."
                                : "Local synced cloud folder..."
                            }
                            className="h-9 flex-1 rounded-lg border border-white/15 bg-[#070B16] px-3 font-mono text-xs text-white"
                          />
                          <button
                            type="button"
                            onClick={async () => {
                              const dir = await pickFolderDialog(
                                pt ? "Escolher pasta sincronizada" : "Pick sync folder",
                              );
                              if (dir) setAddLocalPath(dir);
                            }}
                            className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-white/[0.06] px-3 text-xs font-semibold text-white"
                          >
                            <FolderOpen className="h-3.5 w-3.5" />
                            <span>{pt ? "Pasta" : "Browse"}</span>
                          </button>
                        </div>
                      )}
                    </div>

                    {cloudConnectError && (
                      <div className="rounded-xl border border-red-500/45 bg-red-500/12 p-3 text-xs text-red-200">
                        {cloudConnectError}
                      </div>
                    )}

                    <button
                      type="submit"
                      disabled={connectingCloud}
                      className="inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl bg-[#38BDF8] px-5 font-display text-xs font-bold text-[#060912] hover:brightness-110 disabled:opacity-50"
                    >
                      {connectingCloud ? (
                        <Loader2 className="h-4 w-4 animate-spin" />
                      ) : (
                        <Plus className="h-4 w-4" />
                      )}
                      <span>
                        {(addProvider === "google_drive" ||
                          addProvider === "onedrive" ||
                          addProvider === "dropbox") &&
                        addClientId.trim() &&
                        !addLocalPath.trim()
                          ? pt
                            ? "Entrar no Navegador (OAuth 2.0)"
                            : "Sign In via Browser (OAuth 2.0)"
                          : pt
                            ? "Conectar Conta"
                            : "Connect Account"}
                      </span>
                    </button>
                  </form>
                );
              })()}
            </div>
          )}

          {/* ==============================================================
              6. MOBILE KOTLIN COMPANION SYNC
             ============================================================== */}
          {activeTab === "mobile" && (
            <div className="rounded-2xl border border-[#818CF8]/30 bg-[#0B1024]/85 p-5 space-y-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2.5">
                  <Smartphone className="h-5 w-5 text-[#818CF8]" />
                  <div>
                    <h2 className="font-display text-base font-bold text-white">
                      {pt
                        ? "Sincronização PC ↔ Celular (App Kotlin / Android)"
                        : "PC ↔ Mobile Sync Bridge (Kotlin / Android App)"}
                    </h2>
                    <p className="text-xs text-[#9DA6C2]">
                      {pt
                        ? "Servidor LAN bidirecional pronto para o futuro app Android em Kotlin (capítulos, episódios, favoritos e listas)."
                        : "Bidirectional LAN server ready for your Kotlin Android companion app."}
                    </p>
                  </div>
                </div>
                <span
                  className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-0.5 text-xs font-bold ${
                    mobileSync?.running
                      ? "border-[#10B981]/40 bg-[#10B981]/15 text-[#6EE7B7]"
                      : "border-white/15 bg-white/[0.05] text-[#9DA6C2]"
                  }`}
                >
                  {mobileSync?.running ? (
                    <Wifi className="h-3.5 w-3.5" />
                  ) : (
                    <WifiOff className="h-3.5 w-3.5" />
                  )}
                  <span>
                    {mobileSync?.running
                      ? pt
                        ? "Online na LAN"
                        : "LAN Online"
                      : pt
                        ? "Parado"
                        : "Stopped"}
                  </span>
                </span>
              </div>

              {mobileSync && (
                <div className="grid gap-3 rounded-xl border border-white/10 bg-[#070B16] p-4 sm:grid-cols-2">
                  <div>
                    <div className="text-[11px] font-semibold text-[#858EA8]">
                      {pt ? "Endereço LAN" : "LAN Endpoint"}
                    </div>
                    <div className="mt-0.5 font-mono text-sm font-bold text-[#7DD3FC]">
                      {mobileSync.baseUrl}
                    </div>
                  </div>
                  <div>
                    <div className="text-[11px] font-semibold text-[#858EA8]">
                      {pt ? "PIN de Pareamento" : "Pairing PIN"}
                    </div>
                    <div className="mt-0.5 font-mono text-lg font-extrabold tracking-[0.2em] text-[#6EE7B7]">
                      {mobileSync.pairingPin}
                    </div>
                  </div>
                  <div className="sm:col-span-2 text-xs text-[#9DA6C2]">
                    {pt
                      ? `Protocolo v${mobileSync.protocolVersion} · Documentação Retrofit/Kotlin salva em docs/MOBILE_KOTLIN_SYNC_API.md`
                      : `Protocol v${mobileSync.protocolVersion} · Retrofit/Kotlin spec in docs/MOBILE_KOTLIN_SYNC_API.md`}
                  </div>
                </div>
              )}

              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  disabled={busyMobileSync}
                  onClick={() => void handleToggleMobileSync()}
                  className={`inline-flex h-10 cursor-pointer items-center gap-2 rounded-xl px-4 text-xs font-bold disabled:opacity-50 ${
                    mobileSync?.running
                      ? "border border-red-400/40 bg-red-500/15 text-red-200 hover:bg-red-500/25"
                      : "bg-[#818CF8] text-[#060912] hover:brightness-110"
                  }`}
                >
                  {busyMobileSync ? (
                    <Loader2 className="h-4 w-4 animate-spin" />
                  ) : mobileSync?.running ? (
                    <WifiOff className="h-4 w-4" />
                  ) : (
                    <Wifi className="h-4 w-4" />
                  )}
                  <span>
                    {mobileSync?.running
                      ? pt
                        ? "Parar Servidor"
                        : "Stop Server"
                      : pt
                        ? "Iniciar Servidor Mobile"
                        : "Start Mobile Server"}
                  </span>
                </button>
                <button
                  type="button"
                  disabled={busyMobileSync}
                  onClick={() => void handleRegenerateMobilePin()}
                  className="inline-flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-white/15 bg-white/[0.06] px-3.5 text-xs font-semibold text-white hover:border-[#818CF8]"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{pt ? "Novo PIN" : "New PIN"}</span>
                </button>
                {mobileSync && (
                  <button
                    type="button"
                    onClick={async () => {
                      await navigator.clipboard
                        .writeText(mobileSync.pairingPayloadJson)
                        .catch(() => {});
                      onToast(
                        pt ? "Pareamento copiado!" : "Pairing JSON copied!",
                        mobileSync.baseUrl,
                        "success",
                      );
                    }}
                    className="inline-flex h-10 cursor-pointer items-center gap-1.5 rounded-xl border border-white/15 bg-white/[0.06] px-3.5 text-xs font-semibold text-[#C5CBE0] hover:border-[#38BDF8] hover:text-white"
                  >
                    <Copy className="h-3.5 w-3.5" />
                    <span>{pt ? "Copiar Pareamento" : "Copy Pairing"}</span>
                  </button>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
