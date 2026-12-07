import type { BuiltinSoundPreset } from "./studioSettings";
import { toLocalFileUrl } from "./tauri";

let sharedAudioCtx: AudioContext | null = null;
let activeHtmlAudio: HTMLAudioElement | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext })
      .webkitAudioContext;
  if (!Ctor) return null;
  if (!sharedAudioCtx) {
    sharedAudioCtx = new Ctor();
  }
  if (sharedAudioCtx.state === "suspended") {
    void sharedAudioCtx.resume().catch(() => {});
  }
  return sharedAudioCtx;
}

function playSynthNotes(
  notes: Array<{
    freq: number;
    start: number;
    dur: number;
    type?: OscillatorType;
    gain?: number;
  }>,
  volume01: number,
): void {
  const ctx = getAudioContext();
  if (!ctx) return;
  const now = ctx.currentTime + 0.02;
  const masterGain = ctx.createGain();
  masterGain.gain.setValueAtTime(Math.max(0.01, Math.min(1, volume01)), now);
  masterGain.connect(ctx.destination);

  for (const n of notes) {
    const osc = ctx.createOscillator();
    const g = ctx.createGain();
    osc.type = n.type ?? "sine";
    osc.frequency.setValueAtTime(n.freq, now + n.start);

    const peak = (n.gain ?? 0.28) * Math.max(0.05, volume01);
    g.gain.setValueAtTime(0.0001, now + n.start);
    g.gain.exponentialRampToValueAtTime(peak, now + n.start + 0.018);
    g.gain.exponentialRampToValueAtTime(0.0001, now + n.start + n.dur);

    osc.connect(g);
    g.connect(masterGain);
    osc.start(now + n.start);
    osc.stop(now + n.start + n.dur + 0.03);
  }
}

export async function playDownloadNotificationSound(opts: {
  preset: BuiltinSoundPreset;
  customAudioPath?: string | null;
  volumePct: number;
}): Promise<void> {
  const vol = Math.max(0, Math.min(1, opts.volumePct / 100));
  if (vol <= 0.001) return;

  if (opts.preset === "custom" && opts.customAudioPath) {
    try {
      if (activeHtmlAudio) {
        activeHtmlAudio.pause();
        activeHtmlAudio.currentTime = 0;
      }
      const src = toLocalFileUrl(opts.customAudioPath);
      const audio = new Audio(src);
      audio.volume = vol;
      activeHtmlAudio = audio;
      await audio.play();
      return;
    } catch {
      // Fallback to built-in chime if custom file was moved/deleted
    }
  }

  switch (opts.preset) {
    case "anime_sparkle":
      playSynthNotes(
        [
          { freq: 783.99, start: 0, dur: 0.22, type: "triangle", gain: 0.24 }, // G5
          { freq: 987.77, start: 0.09, dur: 0.24, type: "triangle", gain: 0.26 }, // B5
          { freq: 1174.66, start: 0.18, dur: 0.28, type: "sine", gain: 0.26 }, // D6
          { freq: 1567.98, start: 0.27, dur: 0.52, type: "sine", gain: 0.28 }, // G6
        ],
        vol,
      );
      break;
    case "triumph":
      playSynthNotes(
        [
          { freq: 523.25, start: 0, dur: 0.25, type: "triangle", gain: 0.25 }, // C5
          { freq: 659.25, start: 0.11, dur: 0.28, type: "triangle", gain: 0.26 }, // E5
          { freq: 783.99, start: 0.22, dur: 0.34, type: "triangle", gain: 0.28 }, // G5
          { freq: 1046.5, start: 0.34, dur: 0.62, type: "sine", gain: 0.32 }, // C6
        ],
        vol,
      );
      break;
    case "minimal_ping":
      playSynthNotes(
        [
          { freq: 880, start: 0, dur: 0.18, type: "sine", gain: 0.24 }, // A5
          { freq: 1318.51, start: 0.1, dur: 0.36, type: "sine", gain: 0.26 }, // E6
        ],
        vol,
      );
      break;
    case "chime":
    default:
      playSynthNotes(
        [
          { freq: 587.33, start: 0, dur: 0.28, type: "sine", gain: 0.26 }, // D5
          { freq: 880.0, start: 0.12, dur: 0.34, type: "sine", gain: 0.28 }, // A5
          { freq: 1174.66, start: 0.24, dur: 0.55, type: "triangle", gain: 0.24 }, // D6
        ],
        vol,
      );
      break;
  }
}
