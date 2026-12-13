import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import {
  ArrowLeft,
  AudioLines,
  Check,
  ChevronLeft,
  ChevronRight,
  Gauge,
  ListVideo,
  Maximize,
  Minimize,
  Palette,
  Pause,
  Play,
  Proportions,
  Rewind,
  FastForward,
  Save,
  SkipForward,
  Sparkles,
  Subtitles,
  Volume2,
  VolumeX,
} from "lucide-react";
import type { AppLanguage } from "../../lib/i18n";
import { api, formatSpeed } from "../../lib/tauri";
import { currentOverVideoRects, subscribeOverVideo, useOverVideo } from "../../lib/overVideo";
import { isMultiSeason, nextInPack, packEpisodeLabel, packFileOf, packLaunch } from "../../lib/pack";
import type {
  HostInput,
  MpvChapter,
  MpvTrack,
  PackEpisode,
  PlayerLaunch,
  PlayerOpened,
  PlayerStateSnapshot,
  SkipInterval,
  StreamProgress,
} from "../../types/player";

const HIDE_AFTER_MS = 3000;
const OP_RE = /^(op|opening|intro|abertura)\b/i;
const ED_RE = /^(ed|ending|outro|credits|encerramento)\b/i;
const SPEEDS = [0.5, 0.75, 1, 1.25, 1.5, 2];
/** `volume-max=120` do mpv.conf do usuário. */
const VOLUME_MAX = 120;
let playerMounts = 0;

function fmtTime(s: number | null | undefined): string {
  if (s == null || !Number.isFinite(s)) return "--:--";
  const t = Math.max(0, Math.floor(s));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = t % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}`
    : `${m}:${String(sec).padStart(2, "0")}`;
}

function trackLabel(t: MpvTrack, pt: boolean): string {
  const parts = [t.title, t.lang?.toUpperCase()].filter(Boolean);
  return parts.length ? parts.join(" · ") : `${pt ? "Faixa" : "Track"} ${t.id}`;
}

const PT_TAGS = new Set(["pt", "por", "pt-br", "ptbr", "pob", "pt_br"]);
const EN_TAGS = new Set(["en", "eng", "en-us", "en-gb"]);

/** Português primeiro, depois inglês, depois o resto (mantendo a ordem do arquivo). */
function sortByLangPreference(tracks: MpvTrack[]): MpvTrack[] {
  const rank = (t: MpvTrack) => {
    const lang = (t.lang ?? "").toLowerCase();
    const text = `${lang} ${t.title ?? ""}`.toLowerCase();
    if (PT_TAGS.has(lang) || /portugu|brasil|brazil/.test(text)) return 0;
    if (EN_TAGS.has(lang) || /english|ingl[eê]s/.test(text)) return 1;
    return 2;
  };
  return tracks
    .map((t, i) => ({ t, i }))
    .sort((a, b) => rank(a.t) - rank(b.t) || a.i - b.i)
    .map((x) => x.t);
}

/** Mesmos modos do menu "Video FX > Anime4K" do mpv do usuário (Alt+F1..F12). */
const A4K_GROUPS: Array<{ pt: string; en: string; suffix: string; modes: Array<[string, string]> }> = [
  {
    pt: "Alta qualidade (placa dedicada)",
    en: "High quality (dedicated GPU)",
    suffix: "HQ",
    modes: [["a-hq", "A"], ["b-hq", "B"], ["c-hq", "C"], ["aa-hq", "A+A"], ["bb-hq", "B+B"], ["ca-hq", "C+A"]],
  },
  {
    pt: "Rápido (qualquer placa)",
    en: "Fast (any GPU)",
    suffix: "Fast",
    modes: [["a-fast", "A"], ["b-fast", "B"], ["c-fast", "C"], ["aa-fast", "A+A"], ["bb-fast", "B+B"], ["ca-fast", "C+A"]],
  },
];

function a4kLabel(mode: string, pt: boolean): string {
  if (mode === "off") return pt ? "Desligado" : "Off";
  if (mode === "light") return pt ? "Leve" : "Light";
  if (mode === "strong") return pt ? "Modo A (Fast)" : "Mode A (Fast)";
  for (const g of A4K_GROUPS) {
    const m = g.modes.find(([id]) => id === mode);
    if (m) return `${pt ? "Modo" : "Mode"} ${m[1]} (${g.suffix})`;
  }
  return mode;
}

/** `video-aspect-override` do mpv: "no" = a do arquivo (`label` nulo = "Automática"). */
const ASPECTS: Array<{ value: string; label: string | null; ratio: number }> = [
  { value: "no", label: null, ratio: -1 },
  { value: "16:9", label: "16:9", ratio: 16 / 9 },
  { value: "4:3", label: "4:3", ratio: 4 / 3 },
  { value: "2.35:1", label: "21:9 (2.35:1)", ratio: 2.35 },
];

/** Opção do mpv lida como liga/desliga (flags vêm como bool; `deinterlace` pode vir "yes"/"auto"). */
function isOn(v: unknown): boolean {
  return v === true || v === "yes";
}

type CtxPage = "root" | "subs" | "audio" | "video" | "anime4k" | "speed" | "aspect" | "episodes";

interface SeekBarProps {
  time: number;
  duration: number;
  cacheAhead: number;
  downloadedFrac: number | null;
  chapters: MpvChapter[];
  onSeek: (t: number) => void;
}

function SeekBar({ time, duration, cacheAhead, downloadedFrac, chapters, onSeek }: SeekBarProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<number | null>(null);
  const frac = (clientX: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r || r.width <= 0) return 0;
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width));
  };
  const shown = drag ?? (duration > 0 ? time / duration : 0);
  const cached = duration > 0 ? Math.min(1, (time + cacheAhead) / duration) : 0;
  return (
    <div
      ref={ref}
      className="group relative h-4 cursor-pointer"
      onPointerDown={(e) => {
        (e.target as HTMLElement).setPointerCapture(e.pointerId);
        setDrag(frac(e.clientX));
      }}
      onPointerMove={(e) => drag !== null && setDrag(frac(e.clientX))}
      onPointerUp={(e) => {
        if (drag !== null && duration > 0) onSeek(frac(e.clientX) * duration);
        setDrag(null);
      }}
    >
      <div className="absolute top-1/2 right-0 left-0 h-1.5 -translate-y-1/2 overflow-hidden rounded-full bg-white/10 group-hover:h-2">
        {downloadedFrac !== null && (
          <div className="absolute inset-y-0 left-0 bg-white/15" style={{ width: `${downloadedFrac * 100}%` }} />
        )}
        <div className="absolute inset-y-0 left-0 bg-white/30" style={{ width: `${cached * 100}%` }} />
        <div className="absolute inset-y-0 left-0 bg-[#FF2E63]" style={{ width: `${shown * 100}%` }} />
        {duration > 0 &&
          chapters.map((c, i) => (
            <div key={i} className="absolute inset-y-0 w-0.5 bg-black/60" style={{ left: `${(c.time / duration) * 100}%` }} />
          ))}
      </div>
      {/* Bolinha: vai junto com o arraste e fica no alvo até o vídeo chegar lá. */}
      {duration > 0 && (
        <div
          className={`pointer-events-none absolute top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white shadow ring-2 ring-[#FF2E63] transition-[width,height] ${
            drag !== null ? "h-4 w-4" : "h-3 w-3 group-hover:h-4 group-hover:w-4"
          }`}
          style={{ left: `${shown * 100}%` }}
        />
      )}
      {drag !== null && duration > 0 && (
        <div
          className="absolute -top-7 -translate-x-1/2 rounded bg-black/80 px-1.5 py-0.5 font-mono text-[11px]"
          style={{ left: `${drag * 100}%` }}
        >
          {fmtTime(drag * duration)}
        </div>
      )}
    </div>
  );
}

interface PlayerViewProps {
  lang: AppLanguage;
  launch: PlayerLaunch;
  onClose: () => void;
  onSwitch: (next: PlayerLaunch) => void;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
}

/** Player embutido em tela cheia da janela: o vídeo é uma janela nativa (mpv)
 *  e estes controles aparecem nos recortes dela (ver lib/overVideo.ts). */
export function PlayerView({ lang, launch, onClose, onSwitch, onToast }: PlayerViewProps) {
  const pt = lang === "pt-BR";
  const rootRef = useRef<HTMLDivElement>(null);
  const topRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);
  const centerRef = useRef<HTMLDivElement>(null);
  const skipRef = useRef<HTMLButtonElement>(null);
  const nextRef = useRef<HTMLDivElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const ctxRef = useRef<HTMLDivElement>(null);

  const [st, setSt] = useState<PlayerStateSnapshot>({});
  /** Menu do botão direito: posição (px CSS dentro do player) e página aberta. */
  const [ctx, setCtx] = useState<{ x: number; y: number; page: CtxPage } | null>(null);
  /** Episódios do pacote quando o vídeo é um arquivo de um torrent com vários (temporada/série). */
  const [pack, setPack] = useState<PackEpisode[] | null>(null);
  const [opened, setOpened] = useState<PlayerOpened | null>(null);
  const [status, setStatus] = useState<"opening" | "playing" | "ended" | "error">("opening");
  const [error, setError] = useState<string | null>(null);
  const [stream, setStream] = useState<StreamProgress | null>(null);
  const [controls, setControls] = useState(true);
  const [menu, setMenu] = useState<null | "audio" | "subs" | "speed" | "anime4k">(null);
  const [skips, setSkips] = useState<SkipInterval[]>([]);
  const [fullscreen, setFullscreen] = useState(false);
  const [kept, setKept] = useState(false);
  const [next, setNext] = useState<PlayerLaunch | null>(null);
  const [countdown, setCountdown] = useState<number | null>(null);
  const [anime4k, setAnime4k] = useState("off");
  const hideTimer = useRef<number | null>(null);
  const clickTimer = useRef<number | null>(null);
  const watchedFired = useRef(false);
  const layoutEpoch = useRef(0);
  const launchRef = useRef(launch);
  launchRef.current = launch;

  // Abre (de novo a cada `launch`, ex.: próximo episódio).
  useEffect(() => {
    let cancelled = false;
    setStatus("opening");
    setError(null);
    setOpened(null);
    setSkips([]);
    setNext(null);
    setCountdown(null);
    setKept(false);
    setStream(null);
    setSt({});
    setCtx(null);
    watchedFired.current = false;
    const { keepTarget: _k, onWatched: _w, getNext: _g, ...req } = launch;
    api
      .playerOpen(req)
      .then((o) => {
        if (cancelled) return;
        layoutEpoch.current += 1;
        setOpened(o);
        setStatus("playing");
        if (o.resumedFrom) onToast(pt ? "Continuando de onde parou" : "Resuming where you left off", fmtTime(o.resumedFrom), "info");
      })
      .catch((e) => {
        if (cancelled) return;
        setError(String(e));
        setStatus("error");
      });
    const packFile = packFileOf(launch.source);
    if (packFile == null) {
      setPack(null);
      void launch
        .getNext?.()
        .then((n) => !cancelled && setNext(n))
        .catch(() => {});
    } else {
      // Pacote: a lista do torrent dá o próximo episódio e a página "Episódios"
      // (também ao retomar pelo "Continuar assistindo").
      const src = launch.source;
      const load =
        src.kind === "magnet"
          ? api.streamPackList(src.magnet)
          : src.kind === "p2p" && src.infoHash
            ? api.streamPackListP2p(src.infoHash)
            : null;
      void load
        ?.then((l) => {
          if (cancelled) return;
          setPack(l.episodes);
          const nx = nextInPack(l.episodes, packFile);
          setNext(nx ? packLaunch(launchRef.current, nx, pt, isMultiSeason(l.episodes)) : null);
        })
        .catch(() => {});
    }
    void api
      .appSettingsGet()
      .then((s) => !cancelled && setAnime4k(s.player.anime4k))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [launch]);

  // Ao sair do player: fecha o mpv, para o stream, sai da tela cheia. Adiado um
  // instante para não fechar no desmonte simulado do StrictMode (dev).
  useEffect(() => {
    playerMounts += 1;
    return () => {
      playerMounts -= 1;
      window.setTimeout(() => {
        if (playerMounts === 0) {
          void api.playerClose();
          void api.playerSetFullscreen(false).catch(() => {});
        }
      }, 0);
    };
  }, []);

  // Janela escondida (bandeja) ou minimizada → pausa.
  useEffect(() => {
    const un = api.onAppVisibility(({ visible }) => {
      if (!visible) void api.playerCommand("set-pause", true).catch(() => {});
    });
    return () => void un.then((f) => f());
  }, []);

  const poke = useCallback(() => {
    setControls(true);
    if (hideTimer.current) window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => setControls(false), HIDE_AFTER_MS);
  }, []);
  useEffect(() => {
    poke();
    return () => {
      if (hideTimer.current) window.clearTimeout(hideTimer.current);
    };
  }, [poke]);

  const cmd = useCallback((action: string, value?: string | number | boolean | null) => {
    void api.playerCommand(action, value).catch(() => {});
  }, []);
  const toggleFullscreen = useCallback(() => {
    setFullscreen((f) => {
      void api.playerSetFullscreen(!f).catch(() => {});
      return !f;
    });
  }, []);
  const playNext = useCallback(() => {
    if (next) onSwitch(next);
  }, [next, onSwitch]);

  const mpvTime = st["time-pos"] ?? 0;
  const duration = st.duration ?? 0;
  // Alvo de uma busca (barra, setas, pular abertura): a barra, a bolinha e o relógio
  // já mostram o alvo até o vídeo chegar lá, em vez de voltar e ficar parados.
  const [seekTarget, setSeekTarget] = useState<{ t: number; at: number } | null>(null);
  useEffect(() => {
    if (!seekTarget) return;
    if (Math.abs(mpvTime - seekTarget.t) < 1.5) {
      setSeekTarget(null);
      return;
    }
    const id = window.setTimeout(() => setSeekTarget(null), Math.max(0, 6000 - (Date.now() - seekTarget.at)));
    return () => window.clearTimeout(id);
  }, [mpvTime, seekTarget]);
  const time = seekTarget?.t ?? mpvTime;
  const seekRef = useRef({ time: 0, duration: 0 });
  seekRef.current = { time, duration };
  const seekTo = useCallback(
    (t: number) => {
      const d = seekRef.current.duration;
      const target = Math.max(0, d > 0 ? Math.min(d - 1, t) : t);
      setSeekTarget({ t: target, at: Date.now() });
      cmd("seek-absolute", target);
    },
    [cmd],
  );
  /** Relativo ao alvo atual: várias setas seguidas somam sem voltar. */
  const seekBy = useCallback((delta: number) => seekTo(seekRef.current.time + delta), [seekTo]);
  // Aviso grande de "carregando" só se a espera passar de ~1 s (busca curta não pisca).
  const cacheWait = !!st["paused-for-cache"];
  const [longWait, setLongWait] = useState(false);
  useEffect(() => {
    if (!cacheWait) {
      setLongWait(false);
      return;
    }
    const id = window.setTimeout(() => setLongWait(true), 900);
    return () => window.clearTimeout(id);
  }, [cacheWait]);
  const paused = st.pause ?? false;
  const chapters = useMemo(() => st["chapter-list"] ?? [], [st]);
  const tracks = st["track-list"] ?? [];
  const opInterval = useMemo<SkipInterval | null>(() => {
    const fromSkip = skips.find((s) => s.kind === "op");
    if (fromSkip) return fromSkip;
    const i = chapters.findIndex((c) => OP_RE.test((c.title ?? "").trim()));
    if (i < 0) return null;
    return { kind: "op", start: chapters[i].time, end: chapters[i + 1]?.time ?? chapters[i].time + 90 };
  }, [skips, chapters]);
  const edStart = useMemo(() => {
    const s = skips.find((x) => x.kind === "ed")?.start;
    if (s != null) return s;
    return chapters.find((c) => ED_RE.test((c.title ?? "").trim()))?.time ?? null;
  }, [skips, chapters]);
  const inOp = !!opInterval && time >= opInterval.start && time < opInterval.end - 1;
  const nearEnd = duration > 0 && ((edStart != null && time >= edStart) || duration - time < 45);
  const showNextCard = !!next && (nearEnd || status === "ended");
  const buffering = status === "opening" || longWait;
  /** Espera curta (busca): só um indicador pequeno na barra de baixo. */
  const shortWait = (cacheWait && !longWait) || seekTarget !== null;
  const showControls = controls || paused || status !== "playing" || menu !== null;

  const handleKey = useCallback(
    (key: string, shift = false): boolean => {
      poke();
      switch (key) {
        case " ":
        case "k":
          cmd("toggle-pause");
          return true;
        case "ArrowLeft":
          seekBy(shift ? -30 : -5);
          return true;
        case "ArrowRight":
          seekBy(shift ? 30 : 5);
          return true;
        case "ArrowUp":
          cmd("set-volume", Math.min(VOLUME_MAX, (st.volume ?? 100) + 5));
          return true;
        case "ArrowDown":
          cmd("set-volume", Math.max(0, (st.volume ?? 100) - 5));
          return true;
        case "f":
        case "F11":
          toggleFullscreen();
          return true;
        case "m":
          cmd("toggle-mute");
          return true;
        case "n":
          playNext();
          return true;
        case "s":
          if (opInterval) seekTo(opInterval.end);
          return true;
        case "Escape":
          if (ctx) setCtx(null);
          else if (menu) setMenu(null);
          else if (fullscreen) toggleFullscreen();
          else onClose();
          return true;
        default:
          return false;
      }
    },
    [cmd, poke, st.volume, toggleFullscreen, playNext, opInterval, ctx, menu, fullscreen, onClose, seekBy, seekTo],
  );

  // Fase de captura: o player trata a tecla antes dos modais que ficam por baixo
  // (ex.: Esc não fecha os detalhes do anime enquanto o vídeo está aberto).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement | null)?.tagName === "INPUT" && e.key !== "Escape") return;
      const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      if (handleKey(k, e.shiftKey)) {
        e.preventDefault();
        e.stopImmediatePropagation();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [handleKey]);

  // Entrada vinda da janela nativa do vídeo.
  const inputRef = useRef<(i: HostInput) => void>(() => {});
  inputRef.current = (i: HostInput) => {
    switch (i.kind) {
      case "move":
        poke();
        break;
      case "click":
        if (clickTimer.current) window.clearTimeout(clickTimer.current);
        clickTimer.current = window.setTimeout(() => {
          if (ctx) setCtx(null);
          else if (menu) setMenu(null);
          else cmd("toggle-pause");
          poke();
        }, 230);
        break;
      case "doubleClick":
        if (clickTimer.current) window.clearTimeout(clickTimer.current);
        toggleFullscreen();
        break;
      case "rightClick": {
        // Coordenadas da janela do vídeo (px físicos) → px CSS dentro do player.
        const dpr = window.devicePixelRatio || 1;
        setMenu(null);
        setCtx({ x: i.x / dpr, y: i.y / dpr, page: "root" });
        poke();
        break;
      }
      case "wheel":
        cmd("set-volume", Math.max(0, Math.min(VOLUME_MAX, (st.volume ?? 100) + (i.delta > 0 ? 5 : -5))));
        poke();
        break;
      case "key":
        handleKey(i.key);
        break;
      default:
        break;
    }
  };

  useEffect(() => {
    const subs = [
      api.onPlayerState((s) => setSt((prev) => ({ ...prev, ...s }))),
      api.onPlayerInput((i) => inputRef.current(i)),
      api.onPlayerEnded(({ reason }) => reason === 0 && setStatus("ended")),
      api.onPlayerSkip(({ intervals }) => setSkips(intervals)),
      api.onStreamProgress((p) => setStream(p)),
    ];
    return () => subs.forEach((p) => void p.then((f) => f()));
  }, []);

  // Assistido a partir de 90%.
  useEffect(() => {
    if (!watchedFired.current && duration > 0 && time / duration >= 0.9) {
      watchedFired.current = true;
      launchRef.current.onWatched?.();
    }
  }, [time, duration]);

  // Fim do episódio → próximo em 8 s.
  useEffect(() => {
    if (status !== "ended" || !next) return;
    setCountdown(8);
    const id = window.setInterval(() => setCountdown((c) => (c != null && c > 1 ? c - 1 : 0)), 1000);
    return () => window.clearInterval(id);
  }, [status, next]);
  useEffect(() => {
    if (countdown === 0 && next) onSwitch(next);
  }, [countdown, next, onSwitch]);

  // Legenda sobe enquanto a barra está visível.
  useEffect(() => {
    if (status === "playing") cmd("set-sub-pos", showControls ? 86 : 100);
  }, [showControls, status, cmd]);

  // Recortes: só o que está visível.
  useOverVideo(topRef, showControls);
  useOverVideo(bottomRef, showControls);
  useOverVideo(centerRef, status !== "playing" || buffering);
  useOverVideo(skipRef, inOp);
  useOverVideo(nextRef, showNextCard);
  useOverVideo(menuRef, menu !== null);
  useOverVideo(ctxRef, ctx !== null);

  // Mantém a janela nativa do vídeo alinhada com a tela do player.
  useEffect(() => {
    let last = "";
    let raf = 0;
    const sync = () => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        const root = rootRef.current;
        if (!root) return;
        const dpr = window.devicePixelRatio || 1;
        const r = root.getBoundingClientRect();
        const video = { x: Math.floor(r.left * dpr), y: Math.floor(r.top * dpr), w: Math.ceil(r.width * dpr), h: Math.ceil(r.height * dpr), radius: 0 };
        const holes = currentOverVideoRects(dpr);
        const key = JSON.stringify([layoutEpoch.current, video, holes]);
        if (key === last) return;
        last = key;
        void api.playerSetLayout(video, holes).catch(() => {});
      });
    };
    const unsub = subscribeOverVideo(sync);
    const ro = new ResizeObserver(sync);
    if (rootRef.current) ro.observe(rootRef.current);
    window.addEventListener("resize", sync);
    const iv = window.setInterval(sync, 350);
    sync();
    return () => {
      unsub();
      ro.disconnect();
      window.removeEventListener("resize", sync);
      window.clearInterval(iv);
      cancelAnimationFrame(raf);
    };
  }, []);

  const keep = async () => {
    if (!launch.keepTarget) return;
    try {
      await api.streamKeep(launch.keepTarget);
      setKept(true);
      onToast(
        pt ? "Vai para a biblioteca" : "Will be kept",
        pt
          ? "Ao fechar o player, o episódio entra na pasta do anime e o resto baixa sozinho."
          : "When you close the player, the episode goes to the anime folder and the rest downloads.",
        "success",
      );
    } catch (e) {
      onToast(pt ? "Não deu para manter" : "Could not keep", String(e), "error");
    }
  };

  const setA4k = (mode: string) => {
    setAnime4k(mode);
    cmd("set-anime4k", mode);
    void api.appSettingsSet({ player: { anime4k: mode } }).catch(() => {});
  };

  const downloadedFrac =
    stream && stream.totalBytes > 0 ? Math.min(1, stream.downloadedBytes / stream.totalBytes) : null;
  const panel = "border border-white/10 bg-[#0B0F1A]";
  const iconBtn =
    "flex h-9 w-9 cursor-pointer items-center justify-center rounded-lg text-[#C5CBE0] hover:bg-white/10 hover:text-white";

  // --- Listas dos menus (barra inferior e botão direito usam as mesmas) ---
  const audioTracks = sortByLangPreference(tracks.filter((t) => t.type === "audio"));
  const subTracks = sortByLangPreference(tracks.filter((t) => t.type === "sub"));
  const subDelay = st["sub-delay"] ?? 0;
  const subScale = st["sub-scale"] ?? 1;
  const audioDelay = st["audio-delay"] ?? 0;
  const round1 = (v: number) => Math.round(v * 10) / 10;
  const itemCls = (active: boolean) =>
    `flex w-full items-center gap-2 truncate rounded-lg px-3 py-2 text-left text-xs ${
      active ? "bg-[#FF2E63]/20 text-white" : "text-[#C5CBE0] hover:bg-white/10"
    }`;
  const stepper = (label: string, value: string, onMinus: () => void, onPlus: () => void, onReset: () => void) => (
    <div className="flex items-center justify-between gap-2 px-3 py-1.5 text-xs text-[#9DA6C2]">
      <span>{label}</span>
      <span className="flex items-center gap-1">
        <button type="button" className="rounded bg-white/10 px-2 py-1 hover:bg-white/20" onClick={onMinus}>
          −
        </button>
        <button
          type="button"
          title={pt ? "Voltar ao padrão" : "Reset"}
          onClick={onReset}
          className="min-w-12 rounded px-1 py-1 text-center font-mono text-white hover:bg-white/10"
        >
          {value}
        </button>
        <button type="button" className="rounded bg-white/10 px-2 py-1 hover:bg-white/20" onClick={onPlus}>
          +
        </button>
      </span>
    </div>
  );
  const audioItems = (close: () => void) =>
    audioTracks.length === 0 ? (
      <div className="px-3 py-2 text-xs text-[#9DA6C2]">{pt ? "Sem faixas de áudio" : "No audio tracks"}</div>
    ) : (
      audioTracks.map((t) => (
        <button key={t.id} type="button" onClick={() => { cmd("set-audio", t.id); close(); }} className={itemCls(!!t.selected)}>
          <span className="truncate">{trackLabel(t, pt)}</span>
        </button>
      ))
    );
  const subItems = (close: () => void) => (
    <>
      <button type="button" onClick={() => { cmd("set-sub", "no"); close(); }} className={itemCls(!subTracks.some((t) => t.selected))}>
        {pt ? "Sem legenda" : "Off"}
      </button>
      {subTracks.map((t) => (
        <button key={t.id} type="button" onClick={() => { cmd("set-sub", t.id); close(); }} className={itemCls(!!t.selected)}>
          <span className="truncate">{trackLabel(t, pt)}</span>
        </button>
      ))}
      <div className="mt-1 border-t border-white/10 pt-1">
        {stepper(
          pt ? "Atraso" : "Delay",
          `${subDelay.toFixed(1)}s`,
          () => cmd("set-sub-delay", round1(subDelay - 0.1)),
          () => cmd("set-sub-delay", round1(subDelay + 0.1)),
          () => cmd("set-sub-delay", 0),
        )}
        {stepper(
          pt ? "Tamanho" : "Size",
          `${Math.round(subScale * 100)}%`,
          () => cmd("set-sub-scale", Math.max(0.5, round1(subScale - 0.1))),
          () => cmd("set-sub-scale", Math.min(2.5, round1(subScale + 0.1))),
          () => cmd("set-sub-scale", 1),
        )}
      </div>
    </>
  );
  const speedItems = (close: () => void) =>
    SPEEDS.map((s) => (
      <button key={s} type="button" onClick={() => { cmd("set-speed", s); close(); }} className={itemCls((st.speed ?? 1) === s)}>
        {s}×
      </button>
    ));
  const anime4kItems = (close: () => void) => (
    <>
      <button type="button" onClick={() => { setA4k("off"); close(); }} className={itemCls(anime4k === "off")}>
        {a4kLabel("off", pt)}
      </button>
      {A4K_GROUPS.map((g) => (
        <div key={g.suffix} className="pt-1">
          <div className="px-3 pt-1 pb-0.5 text-[10px] font-semibold tracking-wide text-[#9DA6C2] uppercase">{pt ? g.pt : g.en}</div>
          {g.modes.map(([id, name]) => (
            <button key={id} type="button" onClick={() => { setA4k(id); close(); }} className={itemCls(anime4k === id)}>
              {pt ? "Modo" : "Mode"} {name}
            </button>
          ))}
        </div>
      ))}
      <p className="px-3 pt-1 pb-1 text-[10px] leading-snug text-[#9DA6C2]">
        {pt
          ? "A: vídeo borrado · B: mais suave · C: tira ruído. HQ pesa mais na placa de vídeo."
          : "A: blurry video · B: softer · C: denoise. HQ is heavier on the GPU."}
      </p>
    </>
  );

  // --- Menu do botão direito (uma página por vez: cabe num recorte só) ---
  const closeCtx = () => setCtx(null);
  const goCtx = (page: CtxPage) => setCtx((c) => (c ? { ...c, page } : c));
  const ctxRow = (icon: ReactNode, label: string, value: string | null, onClick: () => void, chevron = false) => (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-xs text-[#E2E6F3] hover:bg-white/10"
    >
      <span className="text-[#9DA6C2]">{icon}</span>
      <span className="flex-1 truncate">{label}</span>
      {value && <span className="max-w-[45%] truncate text-[#9DA6C2]">{value}</span>}
      {chevron && <ChevronRight className="h-3.5 w-3.5 shrink-0 text-[#9DA6C2]" />}
    </button>
  );
  const ctxBack = (title: string, to: CtxPage = "root") => (
    <button
      type="button"
      onClick={() => goCtx(to)}
      className="mb-1 flex w-full items-center gap-1.5 rounded-lg px-2 py-1.5 text-left text-xs font-semibold text-white hover:bg-white/10"
    >
      <ChevronLeft className="h-3.5 w-3.5" />
      {title}
    </button>
  );
  const toggleRow = (label: string, on: boolean, onClick: () => void, hint: string) => (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-xs text-[#E2E6F3] hover:bg-white/10"
    >
      <span
        className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${on ? "border-[#FF2E63] bg-[#FF2E63]" : "border-white/30"}`}
      >
        {on && <Check className="h-3 w-3" />}
      </span>
      <span className="flex-1">
        {label}
        <span className="block text-[10px] text-[#9DA6C2]">{hint}</span>
      </span>
    </button>
  );
  const selectedSub = subTracks.find((t) => t.selected);
  const selectedAudio = audioTracks.find((t) => t.selected);
  const aspectRaw = st["video-aspect-override"];
  const aspectNow = typeof aspectRaw === "number" ? aspectRaw : -1;
  const aspectActive = ASPECTS.find((a) => a.ratio > 0 && Math.abs(a.ratio - aspectNow) < 0.01);
  const autoLabel = pt ? "Automática" : "Auto";
  const vivid = (st.contrast ?? 0) !== 0 || (st.saturation ?? 0) !== 0;
  const deinterlaced = isOn(st.deinterlace);
  const ctxStyle: CSSProperties | undefined = ctx
    ? {
        ...(ctx.x > window.innerWidth - 280 ? { right: Math.max(8, window.innerWidth - ctx.x) } : { left: ctx.x }),
        ...(ctx.y > window.innerHeight * 0.55 ? { bottom: Math.max(8, window.innerHeight - ctx.y) } : { top: ctx.y }),
      }
    : undefined;

  return (
    <div
      ref={rootRef}
      className="fixed inset-0 z-[180] bg-black text-white select-none"
      onMouseMove={poke}
      onMouseDown={(e) => {
        if (ctx && !ctxRef.current?.contains(e.target as Node)) setCtx(null);
      }}
      onContextMenu={(e) => {
        // Botão direito sobre os controles abre o mesmo menu do vídeo.
        e.preventDefault();
        if (ctxRef.current?.contains(e.target as Node)) return;
        setMenu(null);
        setCtx({ x: e.clientX, y: e.clientY, page: "root" });
      }}
    >
      {/* Barra superior */}
      <div
        ref={topRef}
        className={`absolute top-0 right-0 left-0 flex items-center gap-3 bg-[#05070D] px-4 py-3 ${showControls ? "" : "hidden"}`}
      >
        <button type="button" onClick={onClose} className="anime-btn-ghost h-9 px-3 text-xs">
          <ArrowLeft className="h-4 w-4" />
          <span>{pt ? "Voltar" : "Back"}</span>
        </button>
        <div className="min-w-0 flex-1">
          <div className="font-display truncate text-sm font-bold">{launch.title}</div>
          {launch.subtitle && <div className="truncate text-xs text-[#9DA6C2]">{launch.subtitle}</div>}
        </div>
        {opened?.stream && stream && (
          <div className="hidden items-center gap-3 font-mono text-[11px] text-[#9DA6C2] md:flex">
            <span title={pt ? "Onde o episódio fica enquanto você assiste" : "Where the episode lives while you watch"}>
              {stream.storage === "ram" ? (pt ? "Só na RAM" : "RAM only") : pt ? "Temporário" : "Temp file"}
            </span>
            <span>↓ {formatSpeed(stream.downRate)}</span>
            <span>{stream.peers} peers</span>
            {downloadedFrac !== null && <span>{Math.round(downloadedFrac * 100)}%</span>}
          </div>
        )}
        {opened?.stream?.ownSession && launch.keepTarget && (
          <button type="button" disabled={kept} onClick={() => void keep()} className="anime-btn-ghost h-9 px-3 text-xs disabled:opacity-60">
            <Save className="h-4 w-4" />
            <span>{kept ? (pt ? "Será mantido" : "Will be kept") : pt ? "Manter na biblioteca" : "Keep in library"}</span>
          </button>
        )}
      </div>

      {/* Centro: carregando / erro / fim */}
      {(status !== "playing" || buffering) && (
        <div className="pointer-events-none absolute inset-0 flex items-center justify-center">
          <div ref={centerRef} className={`pointer-events-auto w-[min(440px,90vw)] space-y-3 rounded-2xl p-6 text-center ${panel}`}>
            {status === "error" ? (
              <>
                <div className="font-display text-base font-bold">{pt ? "Não deu para tocar" : "Could not play"}</div>
                <p className="text-sm break-words text-[#C5CBE0]">{error}</p>
                <button type="button" onClick={onClose} className="anime-btn-crimson h-9 px-4 text-xs">
                  {pt ? "Fechar" : "Close"}
                </button>
              </>
            ) : status === "ended" ? (
              <>
                <div className="font-display text-base font-bold">{pt ? "Fim do episódio" : "Episode finished"}</div>
                <div className="flex justify-center gap-2">
                  {next && (
                    <button type="button" onClick={playNext} className="anime-btn-crimson h-9 px-4 text-xs">
                      <SkipForward className="h-4 w-4" />
                      <span>{countdown != null ? `${pt ? "Próximo em" : "Next in"} ${countdown}s` : pt ? "Próximo" : "Next"}</span>
                    </button>
                  )}
                  <button type="button" onClick={onClose} className="anime-btn-ghost h-9 px-4 text-xs">
                    {pt ? "Fechar" : "Close"}
                  </button>
                </div>
              </>
            ) : (
              <>
                <div className="mx-auto h-8 w-8 animate-spin rounded-full border-2 border-white/15 border-t-[#FF2E63]" />
                <div className="font-display text-sm font-bold">
                  {stream?.phase === "metadata"
                    ? pt
                      ? "Procurando o torrent…"
                      : "Finding the torrent…"
                    : stream
                      ? pt
                        ? "Carregando o começo do vídeo…"
                        : "Loading the start of the video…"
                      : pt
                        ? "Abrindo…"
                        : "Opening…"}
                </div>
                {stream && (
                  <div className="font-mono text-[11px] text-[#9DA6C2]">
                    {stream.peers} peers · ↓ {formatSpeed(stream.downRate)}
                  </div>
                )}
              </>
            )}
          </div>
        </div>
      )}

      {/* Pular abertura */}
      {inOp && (
        <button
          ref={skipRef}
          type="button"
          onClick={() => opInterval && seekTo(opInterval.end)}
          className={`absolute right-6 bottom-32 inline-flex items-center gap-2 rounded-xl px-4 py-2.5 text-sm font-semibold hover:bg-[#161B2A] ${panel}`}
        >
          <SkipForward className="h-4 w-4" />
          {pt ? "Pular abertura" : "Skip intro"}
        </button>
      )}

      {/* Próximo episódio */}
      {showNextCard && next && status !== "ended" && (
        <div ref={nextRef} className={`absolute right-6 bottom-32 w-72 space-y-2 rounded-xl p-3 ${panel}`}>
          <div className="text-xs text-[#9DA6C2]">{pt ? "Próximo episódio" : "Up next"}</div>
          <div className="truncate text-sm font-semibold">{next.subtitle ?? next.title}</div>
          <button type="button" onClick={playNext} className="anime-btn-crimson h-8 w-full px-3 text-xs">
            <SkipForward className="h-3.5 w-3.5" />
            <span>{pt ? "Assistir agora" : "Play now"}</span>
          </button>
        </div>
      )}

      {/* Menus */}
      {menu && (
        <div ref={menuRef} className={`absolute right-4 bottom-28 max-h-[50vh] w-64 space-y-1 overflow-auto rounded-xl p-2 ${panel}`}>
          {menu === "audio" && audioItems(() => setMenu(null))}
          {menu === "subs" && subItems(() => setMenu(null))}
          {menu === "speed" && speedItems(() => setMenu(null))}
          {menu === "anime4k" && anime4kItems(() => setMenu(null))}
        </div>
      )}

      {/* Menu do botão direito sobre o vídeo (legendas, áudio, filtros…) */}
      {ctx && (
        <div
          ref={ctxRef}
          data-testid="player-ctx-menu"
          style={ctxStyle}
          className={`absolute z-[5] max-h-[70vh] w-64 overflow-auto rounded-xl p-1.5 shadow-2xl ${panel}`}
        >
          {ctx.page === "root" && (
            <>
              {ctxRow(
                paused ? <Play className="h-4 w-4" /> : <Pause className="h-4 w-4" />,
                paused ? (pt ? "Continuar" : "Play") : pt ? "Pausar" : "Pause",
                null,
                () => { cmd("toggle-pause"); closeCtx(); },
              )}
              <div className="my-1 border-t border-white/10" />
              {ctxRow(<Subtitles className="h-4 w-4" />, pt ? "Legendas" : "Subtitles", selectedSub ? trackLabel(selectedSub, pt) : pt ? "Desligada" : "Off", () => goCtx("subs"), true)}
              {ctxRow(<AudioLines className="h-4 w-4" />, pt ? "Áudio" : "Audio", selectedAudio ? trackLabel(selectedAudio, pt) : null, () => goCtx("audio"), true)}
              {ctxRow(<Palette className="h-4 w-4" />, pt ? "Filtros de imagem" : "Video filters", anime4k !== "off" ? `Anime4K ${a4kLabel(anime4k, pt)}` : null, () => goCtx("video"), true)}
              {ctxRow(<Gauge className="h-4 w-4" />, pt ? "Velocidade" : "Speed", `${st.speed ?? 1}×`, () => goCtx("speed"), true)}
              {ctxRow(<Proportions className="h-4 w-4" />, pt ? "Proporção" : "Aspect ratio", aspectActive?.label ?? autoLabel, () => goCtx("aspect"), true)}
              {pack && pack.length > 1 &&
                ctxRow(<ListVideo className="h-4 w-4" />, pt ? "Episódios" : "Episodes", `${pack.filter((e) => !e.extra).length}`, () => goCtx("episodes"), true)}
              <div className="my-1 border-t border-white/10" />
              {inOp && opInterval &&
                ctxRow(<SkipForward className="h-4 w-4" />, pt ? "Pular abertura" : "Skip intro", null, () => { seekTo(opInterval.end); closeCtx(); })}
              {next && ctxRow(<SkipForward className="h-4 w-4" />, pt ? "Próximo episódio" : "Next episode", null, () => { closeCtx(); playNext(); })}
              {ctxRow(
                fullscreen ? <Minimize className="h-4 w-4" /> : <Maximize className="h-4 w-4" />,
                fullscreen ? (pt ? "Sair da tela cheia" : "Exit fullscreen") : pt ? "Tela cheia" : "Fullscreen",
                null,
                () => { toggleFullscreen(); closeCtx(); },
              )}
            </>
          )}
          {ctx.page === "subs" && (
            <>
              {ctxBack(pt ? "Legendas" : "Subtitles")}
              {subItems(closeCtx)}
            </>
          )}
          {ctx.page === "audio" && (
            <>
              {ctxBack(pt ? "Áudio" : "Audio")}
              {audioItems(closeCtx)}
              <div className="mt-1 border-t border-white/10 pt-1">
                {stepper(
                  pt ? "Atraso do áudio" : "Audio delay",
                  `${audioDelay.toFixed(1)}s`,
                  () => cmd("set-audio-delay", round1(audioDelay - 0.1)),
                  () => cmd("set-audio-delay", round1(audioDelay + 0.1)),
                  () => cmd("set-audio-delay", 0),
                )}
              </div>
            </>
          )}
          {ctx.page === "video" && (
            <>
              {ctxBack(pt ? "Filtros de imagem" : "Video filters")}
              {ctxRow(<Sparkles className="h-4 w-4" />, "Anime4K", a4kLabel(anime4k, pt), () => goCtx("anime4k"), true)}
              {toggleRow(
                pt ? "Cores do seu mpv" : "Your mpv colors",
                vivid,
                () => { cmd("set-contrast", vivid ? 0 : 5); cmd("set-saturation", vivid ? 0 : 3); },
                pt ? "Contraste +5 e saturação +3" : "Contrast +5, saturation +3",
              )}
              {toggleRow("Deband", !!st.deband, () => cmd("set-deband", !st.deband), pt ? "Tira o degradê em faixas" : "Removes color banding")}
              {toggleRow(
                pt ? "Desentrelaçar" : "Deinterlace",
                deinterlaced,
                () => cmd("set-deinterlace", !deinterlaced),
                pt ? "Para vídeo de TV antigo (com listras)" : "For old interlaced TV video",
              )}
            </>
          )}
          {ctx.page === "anime4k" && (
            <>
              {ctxBack("Anime4K", "video")}
              {anime4kItems(closeCtx)}
            </>
          )}
          {ctx.page === "speed" && (
            <>
              {ctxBack(pt ? "Velocidade" : "Speed")}
              {speedItems(closeCtx)}
            </>
          )}
          {ctx.page === "episodes" && pack && (
            <>
              {ctxBack(pt ? "Episódios" : "Episodes")}
              {pack.map((e) => {
                const current = e.fileId === packFileOf(launch.source);
                return (
                  <button
                    key={e.fileId}
                    type="button"
                    ref={current ? (el) => el?.scrollIntoView({ block: "center" }) : undefined}
                    onClick={() => {
                      closeCtx();
                      if (current) return;
                      const l = packLaunch(launch, e, pt, isMultiSeason(pack));
                      if (l) onSwitch(l);
                    }}
                    className={itemCls(current)}
                    title={e.name}
                  >
                    <span className="truncate">
                      {e.extra ? "· " : ""}
                      {packEpisodeLabel(e, pt, isMultiSeason(pack))}
                    </span>
                  </button>
                );
              })}
            </>
          )}
          {ctx.page === "aspect" && (
            <>
              {ctxBack(pt ? "Proporção" : "Aspect ratio")}
              {ASPECTS.map((a) => (
                <button
                  key={a.value}
                  type="button"
                  onClick={() => { cmd("set-aspect", a.value); closeCtx(); }}
                  className={itemCls(a.ratio > 0 ? aspectActive?.value === a.value : !aspectActive)}
                >
                  {a.label ?? autoLabel}
                </button>
              ))}
            </>
          )}
        </div>
      )}

      {/* Barra inferior */}
      <div ref={bottomRef} className={`absolute right-0 bottom-0 left-0 space-y-1.5 bg-[#05070D] px-4 pt-2 pb-3 ${showControls ? "" : "hidden"}`}>
        <SeekBar
          time={time}
          duration={duration}
          cacheAhead={st["demuxer-cache-time"] ? Math.max(0, (st["demuxer-cache-time"] ?? 0) - time) : 0}
          downloadedFrac={downloadedFrac}
          chapters={chapters}
          onSeek={seekTo}
        />
        <div className="flex items-center gap-1">
          <button type="button" className={iconBtn} onClick={() => cmd("toggle-pause")} title={pt ? "Pausar (Espaço)" : "Pause (Space)"}>
            {paused ? <Play className="h-5 w-5" /> : <Pause className="h-5 w-5" />}
          </button>
          <button type="button" className={iconBtn} onClick={() => seekBy(-10)} title="-10s">
            <Rewind className="h-4 w-4" />
          </button>
          <button type="button" className={iconBtn} onClick={() => seekBy(10)} title="+10s">
            <FastForward className="h-4 w-4" />
          </button>
          <button type="button" className={iconBtn} onClick={() => cmd("toggle-mute")} title={pt ? "Mudo (M)" : "Mute (M)"}>
            {st.mute ? <VolumeX className="h-4 w-4" /> : <Volume2 className="h-4 w-4" />}
          </button>
          <input
            type="range"
            min={0}
            max={VOLUME_MAX}
            value={Math.round(st.volume ?? 100)}
            onChange={(e) => cmd("set-volume", Number(e.target.value))}
            className="w-24 accent-[#FF2E63]"
            aria-label={pt ? "Volume" : "Volume"}
          />
          <span className="ml-2 font-mono text-xs text-[#C5CBE0]">
            {fmtTime(time)} / {fmtTime(duration)}
          </span>
          {shortWait && (
            <span
              className="ml-1.5 h-3 w-3 animate-spin rounded-full border-2 border-white/20 border-t-[#FF2E63]"
              title={pt ? "Carregando…" : "Loading…"}
            />
          )}
          <div className="flex-1" />
          <button type="button" className={iconBtn} onClick={() => setMenu(menu === "audio" ? null : "audio")} title={pt ? "Áudio" : "Audio"}>
            <AudioLines className="h-4 w-4" />
          </button>
          <button type="button" className={iconBtn} onClick={() => setMenu(menu === "subs" ? null : "subs")} title={pt ? "Legendas" : "Subtitles"}>
            <Subtitles className="h-4 w-4" />
          </button>
          <button type="button" className={iconBtn} onClick={() => setMenu(menu === "speed" ? null : "speed")} title={pt ? "Velocidade" : "Speed"}>
            <Gauge className="h-4 w-4" />
          </button>
          <button
            type="button"
            className={`${iconBtn} ${anime4k !== "off" ? "text-[#FF6B8B]" : ""}`}
            onClick={() => setMenu(menu === "anime4k" ? null : "anime4k")}
            title={pt ? "Melhorar imagem (Anime4K)" : "Enhance image (Anime4K)"}
          >
            <Sparkles className="h-4 w-4" />
          </button>
          {next && (
            <button type="button" className={iconBtn} onClick={playNext} title={pt ? "Próximo episódio (N)" : "Next episode (N)"}>
              <SkipForward className="h-4 w-4" />
            </button>
          )}
          <button type="button" className={iconBtn} onClick={toggleFullscreen} title={pt ? "Tela cheia (F)" : "Fullscreen (F)"}>
            {fullscreen ? <Minimize className="h-4 w-4" /> : <Maximize className="h-4 w-4" />}
          </button>
        </div>
      </div>
    </div>
  );
}
