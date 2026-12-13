// Registro dos elementos do React que aparecem POR CIMA do vídeo nativo.
// A janela do mpv fica sobre a WebView; cada elemento registrado vira um
// recorte (hole) na região dela. Ver docs/ESTADO.md (player embutido).

import { useEffect, type RefObject } from "react";
import type { HoleRect } from "../types/player";

const elements = new Map<number, HTMLElement>();
const listeners = new Set<() => void>();
let nextId = 1;

function notify() {
  for (const l of listeners) l();
}

export function registerOverVideo(el: HTMLElement): () => void {
  const id = nextId++;
  elements.set(id, el);
  notify();
  return () => {
    elements.delete(id);
    notify();
  };
}

export function subscribeOverVideo(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Retângulos atuais em pixels físicos (coordenadas da área cliente). */
export function currentOverVideoRects(dpr = window.devicePixelRatio || 1): HoleRect[] {
  const out: HoleRect[] = [];
  for (const el of elements.values()) {
    if (!el.isConnected) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    const radius = Number.parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
    out.push({
      x: Math.floor(r.left * dpr),
      y: Math.floor(r.top * dpr),
      w: Math.ceil(r.width * dpr),
      h: Math.ceil(r.height * dpr),
      radius: Math.round(radius * dpr),
    });
  }
  return out;
}

/** Registra `ref` como recorte enquanto `active` for true. */
export function useOverVideo(ref: RefObject<HTMLElement | null>, active = true) {
  useEffect(() => {
    const el = ref.current;
    if (!active || !el) return;
    return registerOverVideo(el);
  }, [ref, active]);
}
