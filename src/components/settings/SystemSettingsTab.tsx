import { useEffect, useState } from "react";
import { Bug, FolderOpen, MonitorCog, RefreshCw } from "lucide-react";
import type { AppLanguage } from "../../lib/i18n";
import { api } from "../../lib/tauri";
import type { AppSettings } from "../../types/player";

interface Props {
  lang: AppLanguage;
  onToast: (title: string, desc?: string, tone?: "info" | "success" | "error") => void;
  onCheckUpdate: () => Promise<void>;
  onOpenFeedback: () => void;
}

/** Aba "Sistema & Atualizações": bandeja, iniciar com o Windows, atualização, feedback e log. */
export function SystemSettingsTab({ lang, onToast, onCheckUpdate, onOpenFeedback }: Props) {
  const pt = lang === "pt-BR";
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [version, setVersion] = useState("");
  const [checking, setChecking] = useState(false);

  useEffect(() => {
    void api.appSettingsGet().then(setSettings).catch(() => {});
    void api.appVersion().then(setVersion).catch(() => {});
  }, []);

  const patch = async (p: Record<string, unknown>) => {
    try {
      setSettings(await api.appSettingsSet(p));
    } catch (e) {
      onToast(pt ? "Erro ao salvar" : "Save failed", String(e), "error");
    }
  };

  const toggleAutostart = async (enabled: boolean) => {
    try {
      const on = await api.appSetAutostart(enabled);
      setSettings((s) => (s ? { ...s, autostart: on } : s));
    } catch (e) {
      onToast(pt ? "Não deu para mudar" : "Could not change", String(e), "error");
    }
  };

  const openLogs = async () => {
    const dir = await api.logsFolderPath().catch(() => null);
    if (dir) await api.openFolderInExplorer(dir);
  };

  if (!settings) return null;
  const row = "flex cursor-pointer items-start gap-3 rounded-xl border border-white/10 bg-white/[0.04] p-4 text-sm text-[#C5CBE0]";

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h2 className="font-display flex items-center gap-2 text-lg font-bold text-white">
          <MonitorCog className="h-5 w-5 text-[#FF6B8B]" />
          {pt ? "Sistema & Atualizações" : "System & Updates"}
        </h2>
        <p className="text-sm text-[#9DA6C2]">{pt ? `Versão instalada: ${version}` : `Installed version: ${version}`}</p>
      </header>

      <label className={row}>
        <input type="checkbox" checked={settings.keepInTray} onChange={(e) => void patch({ keepInTray: e.target.checked })} className="mt-0.5 h-4 w-4 accent-[#FF2E63]" />
        <span>
          <span className="block font-semibold text-white">{pt ? "Manter em segundo plano" : "Keep running in background"}</span>
          {pt
            ? "Fechar a janela deixa o Yozora perto do relógio, terminando downloads. Para sair: botão direito no ícone → Sair."
            : "Closing the window keeps Yozora near the clock, finishing downloads. To quit: right-click the icon → Quit."}
        </span>
      </label>

      <label className={row}>
        <input type="checkbox" checked={settings.autostart} onChange={(e) => void toggleAutostart(e.target.checked)} className="mt-0.5 h-4 w-4 accent-[#FF2E63]" />
        <span>
          <span className="block font-semibold text-white">{pt ? "Iniciar com o Windows" : "Start with Windows"}</span>
          {pt ? "Abre minimizado na bandeja ao ligar o PC." : "Opens minimized in the tray when the PC starts."}
        </span>
      </label>

      <section className="space-y-2">
        <h3 className="text-sm font-semibold text-white">{pt ? "Atualizações" : "Updates"}</h3>
        <div className="flex flex-wrap items-center gap-2">
          <select
            value={settings.updateChannel}
            onChange={(e) => void patch({ updateChannel: e.target.value })}
            className="h-10 rounded-xl border border-white/15 bg-[#090D1A] px-3 text-xs text-white"
          >
            <option value="stable">{pt ? "Estável (recomendado)" : "Stable (recommended)"}</option>
            <option value="beta">{pt ? "Beta (novidades antes)" : "Beta (early features)"}</option>
          </select>
          <button
            type="button"
            disabled={checking}
            onClick={async () => {
              setChecking(true);
              await onCheckUpdate().finally(() => setChecking(false));
            }}
            className="anime-btn-ghost h-10 px-4 text-xs disabled:opacity-50"
          >
            <RefreshCw className={`h-4 w-4 ${checking ? "animate-spin" : ""}`} />
            <span>{pt ? "Verificar agora" : "Check now"}</span>
          </button>
        </div>
      </section>

      <section className="flex flex-wrap gap-2">
        <button type="button" onClick={onOpenFeedback} className="anime-btn-crimson h-10 px-4 text-xs">
          <Bug className="h-4 w-4" />
          <span>{pt ? "Relatar bug / Sugerir melhoria" : "Report bug / Suggest"}</span>
        </button>
        <button type="button" onClick={() => void openLogs()} className="anime-btn-ghost h-10 px-4 text-xs">
          <FolderOpen className="h-4 w-4" />
          <span>{pt ? "Abrir pasta de logs" : "Open logs folder"}</span>
        </button>
      </section>
    </div>
  );
}
