// Tipos do player embutido (libmpv) e do streaming sem disco.

import type { LibraryEntry, UpsertEntryInput } from "./anime";

export type PlayerSource =
  | { kind: "file"; path: string }
  /** `fileId` = arquivo escolhido na lista do pacote (temporada/série inteira). */
  | { kind: "magnet"; magnet: string; episode?: number | null; fileId?: number | null }
  /** `infoHash` acha o mesmo torrent mesmo se o id mudar entre aberturas do app. */
  | { kind: "p2p"; torrentId: number; infoHash?: string | null; fileId?: number | null };

/** Um vídeo de um pacote de episódios, já na ordem de assistir. */
export interface PackEpisode {
  fileId: number;
  name: string;
  folder: string | null;
  season: number | null;
  episode: number | null;
  /** Abertura/encerramento sem crédito, OVA, especial: fica no fim. */
  extra: boolean;
  size: number;
}

export interface PackListing {
  infoHash: string;
  episodes: PackEpisode[];
}

/** Em qual "Continuar assistindo" o vídeo aparece. */
export type WatchCategory = "anime" | "movie" | "series";

/** Argumentos de `api.libraryToggleUnit` para marcar o episódio como assistido. */
export interface WatchedUnit {
  input: UpsertEntryInput;
  unitId: string;
  unitNumber?: number | null;
  unitLabel?: string | null;
  completed: boolean;
}

export interface PlayerOpenRequest {
  source: PlayerSource;
  title: string;
  subtitle?: string | null;
  coverUrl?: string | null;
  /** Chave do progresso, ex.: "anime:<anilistId>:ep:3". */
  progressKey: string;
  malId?: number | null;
  episode?: number | null;
  startAt?: number | null;
  /** Filmes/séries: legenda baixada e carregada no vídeo. */
  subtitleTrack?: {
    imdbId: string;
    mediaType: string;
    title: string;
    season?: number | null;
    episode?: number | null;
    releaseHint?: string | null;
    lang: string;
  } | null;
  category?: WatchCategory | null;
  /** Junta os episódios da mesma obra, ex.: "anime:<anilistId>". */
  groupKey?: string | null;
  /** Marca o episódio na biblioteca ao passar de 90% (também ao retomar). */
  watchedUnit?: WatchedUnit | null;
}

export interface KeepTarget {
  folder: string;
  title: string;
  episodeLabel?: string | null;
  episodeNumber?: number | null;
  coverUrl?: string | null;
}

/** O que o app pede para tocar (pedido + ações extras do lado do React). */
export interface PlayerLaunch extends PlayerOpenRequest {
  /** "Manter na biblioteca" (só streams de magnet). */
  keepTarget?: KeepTarget | null;
  /** Chamado uma vez ao passar de 90%. */
  onWatched?: () => void;
  /** Próximo episódio, se houver. */
  getNext?: () => Promise<PlayerLaunch | null>;
  /** Biblioteca atualizada ao marcar assistido (usado nos episódios do mesmo pacote). */
  onLibraryEntryUpdated?: (entry: LibraryEntry) => void;
}

export interface StreamStarted {
  url: string;
  fileName: string;
  fileSize: number;
  storage: "ram" | "disk" | string;
  ownSession: boolean;
}

export interface PlayerOpened {
  title: string;
  resumedFrom: number | null;
  stream: StreamStarted | null;
}

export interface PlayerAvailability {
  available: boolean;
  reason: string | null;
  version: string | null;
}

export interface StreamProgress {
  phase: "metadata" | "buffering" | "ready" | "playing" | string;
  downloadedBytes: number;
  totalBytes: number;
  downRate: number;
  peers: number;
  storage: string;
  ramBytes: number;
  ready: boolean;
}

export interface MpvTrack {
  id: number;
  type: "video" | "audio" | "sub" | string;
  title?: string;
  lang?: string;
  selected?: boolean;
  codec?: string;
  default?: boolean;
  external?: boolean;
}

export interface MpvChapter {
  title?: string;
  time: number;
}

/** Propriedades observadas do mpv (nomes como no mpv). */
export interface PlayerStateSnapshot {
  "time-pos"?: number | null;
  duration?: number | null;
  pause?: boolean;
  volume?: number;
  mute?: boolean;
  speed?: number;
  "track-list"?: MpvTrack[];
  "chapter-list"?: MpvChapter[];
  "paused-for-cache"?: boolean;
  "demuxer-cache-time"?: number | null;
  aid?: number | string | false;
  sid?: number | string | false;
  "sub-delay"?: number;
  "eof-reached"?: boolean;
  deband?: boolean;
  /** mpv novo: "no" | "yes" | "auto"; antigo: bool. */
  deinterlace?: boolean | string;
  "sub-scale"?: number;
  /** Proporção forçada; ≤ 0 ou "no" = a do arquivo. */
  "video-aspect-override"?: number | string;
  "audio-delay"?: number;
  contrast?: number;
  saturation?: number;
}

export type HostInput =
  | { kind: "move" }
  | { kind: "click" }
  | { kind: "doubleClick" }
  /** Posição na área do vídeo em pixels físicos. */
  | { kind: "rightClick"; x: number; y: number }
  | { kind: "wheel"; delta: number }
  | { kind: "key"; key: string };

export interface SkipInterval {
  kind: "op" | "ed" | string;
  start: number;
  end: number;
}

export interface WatchProgress {
  key: string;
  title: string;
  subtitle: string | null;
  coverUrl: string | null;
  position: number;
  duration: number;
  updatedAt: string;
  finished: boolean;
  category?: WatchCategory | null;
  groupKey?: string | null;
  /** Pedido para reabrir o vídeo daqui (sem `startAt`). */
  reopen?: PlayerOpenRequest | null;
}

export interface PlayerSettings {
  storageMode: "auto" | "ram" | "disk" | string;
  bufferMinutes: number;
  pauseDownloads: boolean;
  /** "off", um modo do menu (ex.: "a-hq", "c-fast") ou os antigos "light"/"strong". */
  anime4k: string;
  audioLangs: string;
  subLangs: string;
}

export interface AppSettings {
  player: PlayerSettings;
  keepInTray: boolean;
  trayHintShown: boolean;
  autostart: boolean;
  updateChannel: "stable" | "beta" | string;
  lastUpdateNotes: UpdateInfo | null;
}

export interface ChangelogSection {
  title: string;
  items: string[];
}

export interface UpdateInfo {
  version: string;
  name: string;
  publishedAt: string;
  notes: string;
  sections: ChangelogSection[];
  htmlUrl: string;
  prerelease: boolean;
  assets: { name: string; browser_download_url: string; size: number }[];
  fullSize: number;
}

export interface UpdateProgress {
  file: string;
  received: number;
  total: number;
}

export interface FeedbackDraft {
  url: string;
  truncated: boolean;
  fullBody: string;
}

export interface HoleRect {
  x: number;
  y: number;
  w: number;
  h: number;
  radius: number;
}
