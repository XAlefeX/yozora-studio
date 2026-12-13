import { useEffect, useState } from "react";
import { Eraser, Languages, Save } from "lucide-react";
import type { AppLanguage } from "../../lib/i18n";
import { api } from "../../lib/tauri";
import type { LibrarySettings } from "../../types/anime";

export interface TranslationProviderOption {
  id: string;
  label: [pt: string, en: string];
  desc: [pt: string, en: string];
  needsKey: boolean;
  needsEndpoint: boolean;
}

/** Provedores do tradutor de mangá. A Fase 6 adiciona o Google Lens. */
export const TRANSLATION_PROVIDERS: TranslationProviderOption[] = [
  {
    id: "builtin",
    label: ["Google Tradutor (grátis)", "Google Translate (free)"],
    desc: ["Sem chave. Usa o contexto das páginas vizinhas.", "No key. Uses neighbor pages as context."],
    needsKey: false,
    needsEndpoint: false,
  },
  {
    id: "gemini",
    label: ["Gemini (IA)", "Gemini (AI)"],
    desc: ["Tradução mais natural. Precisa de chave da API do Google AI Studio.", "More natural. Needs a Google AI Studio API key."],
    needsKey: true,
    needsEndpoint: false,
  },
  {
    id: "openai_compatible",
    label: ["IA compatível com OpenAI", "OpenAI-compatible AI"],
    desc: ["OpenRouter, LM Studio, Ollama etc. Informe endpoint, modelo e chave.", "OpenRouter, LM Studio, Ollama etc. Set endpoint, model and key."],
    needsKey: true,
    needsEndpoint: true,
  },
];

interface Props {
  lang: AppLanguage;
  librarySettings: LibrarySettings;
  onUpdateLibrarySettings: (next: LibrarySettings) => Promise<void>;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
  /** Linhas extras no topo (ex.: motor de OCR, adicionado na Fase 6). */
  extra?: React.ReactNode;
}

export function TranslationSettingsTab({ lang, librarySettings, onUpdateLibrarySettings, onToast, extra }: Props) {
  const pt = lang === "pt-BR";
  const [draft, setDraft] = useState<LibrarySettings>(librarySettings);
  const [saving, setSaving] = useState(false);
  useEffect(() => setDraft(librarySettings), [librarySettings]);

  const provider = TRANSLATION_PROVIDERS.find((p) => p.id === draft.translatorProvider) ?? TRANSLATION_PROVIDERS[0];
  const dirty = JSON.stringify(draft) !== JSON.stringify(librarySettings);

  const save = async () => {
    setSaving(true);
    try {
      await onUpdateLibrarySettings(draft);
      onToast(pt ? "Tradução salva" : "Translation saved", undefined, "success");
    } catch (err) {
      onToast(pt ? "Erro ao salvar" : "Save failed", String(err), "error");
    } finally {
      setSaving(false);
    }
  };

  const clearCache = async () => {
    try {
      const n = await api.translationClearCache();
      onToast(pt ? "Cache de tradução limpo" : "Translation cache cleared", pt ? `${n} item(ns) apagado(s)` : `${n} item(s) removed`, "success");
    } catch (err) {
      onToast(pt ? "Erro" : "Error", String(err), "error");
    }
  };

  const input = "h-10 w-full rounded-xl border border-white/15 bg-[#090D1A]/80 px-3.5 text-xs text-white placeholder-[#858EA8]";

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h2 className="font-display flex items-center gap-2 text-lg font-bold text-white">
          <Languages className="h-5 w-5 text-[#FF6B8B]" />
          {pt ? "Tradução de mangás" : "Manga translation"}
        </h2>
        <p className="text-sm text-[#9DA6C2]">
          {pt ? "Como o leitor reconhece e traduz os balões." : "How the reader recognizes and translates speech bubbles."}
        </p>
      </header>

      {extra}

      <section className="space-y-3">
        <h3 className="text-sm font-semibold text-white">{pt ? "Leitura do texto (OCR)" : "Text reading (OCR)"}</h3>
        <div className="grid gap-2 sm:grid-cols-2">
          {(
            [
              ["lens", pt ? "Google Lens (recomendado)" : "Google Lens (recommended)", pt ? "Lê japonês, coreano, chinês e inglês, inclusive texto vertical. Precisa de internet." : "Reads Japanese, Korean, Chinese and English, including vertical text. Needs internet."],
              ["local", pt ? "Local (offline)" : "Local (offline)", pt ? "Só inglês, roda no seu PC. Usado sozinho quando o Lens falha." : "English only, runs on your PC. Used automatically if Lens fails."],
            ] as const
          ).map(([id, label, desc]) => {
            const active = (draft.ocrEngine ?? "lens") === id;
            return (
              <button
                key={id}
                type="button"
                onClick={() => setDraft({ ...draft, ocrEngine: id })}
                className={`rounded-xl border p-3 text-left transition-colors ${
                  active ? "border-[#FF2E63] bg-[#FF2E63]/10" : "border-white/10 bg-white/[0.04] hover:bg-white/[0.08]"
                }`}
              >
                <div className="text-sm font-semibold text-white">{label}</div>
                <div className="text-xs text-[#9DA6C2]">{desc}</div>
              </button>
            );
          })}
        </div>
      </section>

      <section className="space-y-3">
        <h3 className="text-sm font-semibold text-white">{pt ? "Provedor de tradução" : "Translation provider"}</h3>
        <div className="grid gap-2 sm:grid-cols-2">
          {TRANSLATION_PROVIDERS.map((p) => {
            const active = provider.id === p.id;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => setDraft({ ...draft, translatorProvider: p.id })}
                className={`rounded-xl border p-3 text-left transition-colors ${
                  active ? "border-[#FF2E63] bg-[#FF2E63]/10" : "border-white/10 bg-white/[0.04] hover:bg-white/[0.08]"
                }`}
              >
                <div className="text-sm font-semibold text-white">{p.label[pt ? 0 : 1]}</div>
                <div className="text-xs text-[#9DA6C2]">{p.desc[pt ? 0 : 1]}</div>
              </button>
            );
          })}
        </div>
        {provider.needsEndpoint && (
          <div className="grid gap-2 sm:grid-cols-2">
            <input
              className={input}
              placeholder={pt ? "Endpoint (ex.: https://openrouter.ai/api/v1)" : "Endpoint (e.g. https://openrouter.ai/api/v1)"}
              value={draft.translatorEndpoint ?? ""}
              onChange={(e) => setDraft({ ...draft, translatorEndpoint: e.target.value || null })}
            />
            <input
              className={input}
              placeholder={pt ? "Modelo (ex.: gpt-4o-mini)" : "Model (e.g. gpt-4o-mini)"}
              value={draft.translatorModel ?? ""}
              onChange={(e) => setDraft({ ...draft, translatorModel: e.target.value || null })}
            />
          </div>
        )}
        {provider.needsKey && (
          <input
            type="password"
            autoComplete="off"
            className={input}
            placeholder={pt ? "Chave da API (fica só neste PC)" : "API key (stays on this PC)"}
            value={draft.translatorApiKey ?? ""}
            onChange={(e) => setDraft({ ...draft, translatorApiKey: e.target.value || null })}
          />
        )}
      </section>

      <label className="flex cursor-pointer items-center gap-3 text-sm text-[#C5CBE0]">
        <input
          type="checkbox"
          checked={draft.ocrAutoTranslateScroll}
          onChange={(e) => setDraft({ ...draft, ocrAutoTranslateScroll: e.target.checked })}
          className="h-4 w-4 accent-[#FF2E63]"
        />
        {pt ? "Traduzir automaticamente as páginas ao rolar" : "Auto-translate pages while scrolling"}
      </label>

      <div className="flex flex-wrap gap-2">
        <button type="button" disabled={!dirty || saving} onClick={() => void save()} className="anime-btn-crimson h-10 px-5 text-xs disabled:opacity-40">
          <Save className="h-4 w-4" />
          <span>{pt ? "Salvar" : "Save"}</span>
        </button>
        <button type="button" onClick={() => void clearCache()} className="anime-btn-ghost h-10 px-5 text-xs">
          <Eraser className="h-4 w-4" />
          <span>{pt ? "Limpar cache de traduções" : "Clear translation cache"}</span>
        </button>
      </div>
    </div>
  );
}
