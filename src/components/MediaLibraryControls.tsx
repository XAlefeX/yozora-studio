import { useEffect, useState } from "react";
import {
  BookmarkPlus,
  Check,
  CheckCheck,
  Heart,
  Loader2,
  Plus,
  Save,
  Star,
  Trash2,
} from "lucide-react";
import { uiCopy, type AppLanguage } from "../lib/i18n";
import { api } from "../lib/tauri";
import type {
  CustomList,
  LibraryEntry,
  UpsertEntryInput,
  WatchStatus,
} from "../types/anime";

interface MediaLibraryControlsProps {
  lang: AppLanguage;
  entryInput: UpsertEntryInput;
  entry: LibraryEntry | null;
  customLists: CustomList[];
  autoSave: boolean;
  onToggleAutoSave: (next: boolean) => void;
  onEntryUpdated: (entry: LibraryEntry) => void;
  onEntryRemoved?: (entryKey: string) => void;
  onCreateList: (name: string) => Promise<CustomList | null>;
  onMarkAllCompleted?: () => Promise<void>;
  markAllLabel?: string;
  unitLabelPlural?: string;
  accent?: "crimson" | "gold" | "emerald";
}

export function MediaLibraryControls({
  lang,
  entryInput,
  entry,
  customLists,
  autoSave,
  onToggleAutoSave,
  onEntryUpdated,
  onEntryRemoved,
  onCreateList,
  onMarkAllCompleted,
  markAllLabel,
  unitLabelPlural,
  accent = "crimson",
}: MediaLibraryControlsProps) {
  const t = uiCopy(lang);
  const pt = lang === "pt-BR";

  const [isFavorite, setIsFavorite] = useState(Boolean(entry?.isFavorite));
  const [watchStatus, setWatchStatus] = useState<string>(
    entry?.watchStatus ?? "plan_to",
  );
  const [userRating, setUserRating] = useState<number | null>(
    entry?.userRating ?? null,
  );
  const [listIds, setListIds] = useState<string[]>(entry?.listIds ?? []);
  const [dirty, setDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const [savedFlash, setSavedFlash] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [showListMenu, setShowListMenu] = useState(false);
  const [newListName, setNewListName] = useState("");
  const [markingAll, setMarkingAll] = useState(false);
  const [removing, setRemoving] = useState(false);

  useEffect(() => {
    setIsFavorite(Boolean(entry?.isFavorite));
    setWatchStatus(entry?.watchStatus ?? "plan_to");
    setUserRating(entry?.userRating ?? null);
    setListIds(entry?.listIds ?? []);
    setDirty(false);
  }, [
    entry?.entryKey,
    entry?.isFavorite,
    entry?.watchStatus,
    entry?.userRating,
    entry?.updatedAt,
  ]);

  const persistNow = async (overrides?: {
    isFavorite?: boolean;
    watchStatus?: string;
    userRating?: number | null;
    listIds?: string[];
  }) => {
    setSaving(true);
    setSaveError(null);
    try {
      const updated = await api.libraryUpsertEntry({
        ...entryInput,
        isFavorite: overrides?.isFavorite ?? isFavorite,
        watchStatus: overrides?.watchStatus ?? watchStatus,
        userRating:
          overrides && "userRating" in overrides
            ? overrides.userRating
            : userRating,
        listIds: overrides?.listIds ?? listIds,
      });
      setDirty(false);
      setSavedFlash(true);
      window.setTimeout(() => setSavedFlash(false), 1800);
      onEntryUpdated(updated);
    } catch (err) {
      setSaveError(String(err));
    } finally {
      setSaving(false);
    }
  };

  // ALWAYS persist Favorites, Status, Ratings, and Custom Lists immediately so clicks NEVER silently drop!
  const handleToggleFavorite = () => {
    const next = !isFavorite;
    setIsFavorite(next);
    void persistNow({ isFavorite: next });
  };

  const handleStatusChange = (next: WatchStatus) => {
    setWatchStatus(next);
    void persistNow({ watchStatus: next });
  };

  const handleRatingClick = (score: number) => {
    const next = userRating === score ? null : score;
    setUserRating(next);
    void persistNow({ userRating: next });
  };

  const handleToggleList = (lid: string) => {
    const next = listIds.includes(lid)
      ? listIds.filter((id) => id !== lid)
      : [...listIds, lid];
    setListIds(next);
    void persistNow({ listIds: next });
  };

  const completedCount = entry?.completedUnits.length ?? 0;
  const totalCount = entry?.totalUnits ?? entryInput.totalUnits ?? null;
  const remaining =
    totalCount && totalCount > 0 ? Math.max(totalCount - completedCount, 0) : null;

  const accentBorder =
    accent === "gold"
      ? "border-[#F59E0B]/30 bg-[#F59E0B]/[0.06]"
      : accent === "emerald"
        ? "border-[#10B981]/30 bg-[#10B981]/[0.06]"
        : "border-[#FF2E63]/30 bg-[#FF2E63]/[0.06]";

  const userCustomLists = customLists.filter((l) => !l.system);

  return (
    <div className={`rounded-xl border p-3.5 ${accentBorder}`}>
      <div className="flex flex-wrap items-center gap-2">
        {/* Favorite Heart */}
        <button
          type="button"
          onClick={handleToggleFavorite}
          className={`inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-xs font-bold transition-colors ${
            isFavorite
              ? "bg-[#FF2E63] text-white shadow-sm shadow-[#FF2E63]/30"
              : "border border-white/15 bg-[#0D1222] text-[#E2E6F3] hover:border-[#FF2E63]/60"
          }`}
        >
          <Heart className={`h-3.5 w-3.5 ${isFavorite ? "fill-white" : ""}`} />
          <span>{isFavorite ? t.favoriteActive : t.favoriteAdd}</span>
        </button>

        {/* Status Selector */}
        <select
          value={watchStatus}
          onChange={(e) => handleStatusChange(e.target.value as WatchStatus)}
          className="h-9 cursor-pointer rounded-lg border border-white/15 bg-[#0D1222] px-2.5 text-xs font-semibold text-[#F8F9FC]"
        >
          <option value="plan_to">{t.statusPlanTo}</option>
          <option value="watching">{t.statusWatching}</option>
          <option value="completed">{t.statusCompleted}</option>
          <option value="on_hold">{t.statusOnHold}</option>
          <option value="dropped">{t.statusDropped}</option>
        </select>

        {/* Custom Lists Dropdown */}
        <div className="relative">
          <button
            type="button"
            onClick={() => setShowListMenu((v) => !v)}
            className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-white/15 bg-[#0D1222] px-3 text-xs font-semibold text-[#E2E6F3] hover:border-white/30"
          >
            <BookmarkPlus className="h-3.5 w-3.5 text-[#38BDF8]" />
            <span>
              {pt ? "Listas" : "Lists"}
              {listIds.length > 0 ? ` (${listIds.length})` : ""}
            </span>
          </button>

          {showListMenu && (
            <div className="absolute left-0 top-10 z-30 w-64 rounded-xl border border-white/15 bg-[#0B1020] p-2.5 shadow-2xl">
              <div className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[#9DA6C2]">
                {pt ? "Adicionar a Listas Personalizadas" : "Add to Custom Lists"}
              </div>
              <div className="max-h-40 space-y-1 overflow-y-auto">
                {userCustomLists.length === 0 ? (
                  <p className="py-1.5 text-xs text-[#858EA8]">
                    {pt ? "Crie sua primeira lista abaixo" : "Create your first list below"}
                  </p>
                ) : (
                  userCustomLists.map((lst) => {
                    const active = listIds.includes(lst.id);
                    return (
                      <button
                        key={lst.id}
                        type="button"
                        onClick={() => handleToggleList(lst.id)}
                        className={`flex w-full cursor-pointer items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs font-medium ${
                          active
                            ? "bg-[#38BDF8]/20 text-white"
                            : "text-[#C5CBE0] hover:bg-white/[0.06]"
                        }`}
                      >
                        <span className="truncate">{lst.name}</span>
                        {active && <Check className="h-3.5 w-3.5 text-[#38BDF8]" />}
                      </button>
                    );
                  })
                )}
              </div>
              <form
                onSubmit={async (e) => {
                  e.preventDefault();
                  const nm = newListName.trim();
                  if (!nm) return;
                  const created = await onCreateList(nm);
                  if (created) {
                    handleToggleList(created.id);
                    setNewListName("");
                  }
                }}
                className="mt-2 flex items-center gap-1.5 border-t border-white/10 pt-2"
              >
                <input
                  type="text"
                  value={newListName}
                  onChange={(e) => setNewListName(e.target.value)}
                  placeholder={pt ? "Nova lista..." : "New list..."}
                  className="h-8 flex-1 rounded-md border border-white/15 bg-[#070B16] px-2 text-xs text-white placeholder-[#7C85A0]"
                />
                <button
                  type="submit"
                  className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-md bg-[#38BDF8] text-[#090B12] hover:brightness-110"
                >
                  <Plus className="h-4 w-4" />
                </button>
              </form>
            </div>
          )}
        </div>

        {/* Mark All Completed CTA (for long Anime, Series, or Manga!) */}
        {onMarkAllCompleted && (
          <button
            type="button"
            disabled={markingAll}
            onClick={async () => {
              setMarkingAll(true);
              try {
                await onMarkAllCompleted();
              } finally {
                setMarkingAll(false);
              }
            }}
            className="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-lg border border-[#10B981]/40 bg-[#10B981]/15 px-3 text-xs font-bold text-[#6EE7B7] hover:bg-[#10B981]/25 disabled:opacity-50"
          >
            {markingAll ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <CheckCheck className="h-3.5 w-3.5" />
            )}
            <span>{markAllLabel ?? t.markAllWatched}</span>
          </button>
        )}

        {/* Auto-Save / Manual Save Toggle */}
        <div className="ml-auto flex items-center gap-2">
          <button
            type="button"
            onClick={() => onToggleAutoSave(!autoSave)}
            className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 text-[11px] font-semibold ${
              autoSave
                ? "border-[#10B981]/35 bg-[#10B981]/12 text-[#6EE7B7]"
                : "border-white/15 bg-[#0D1222] text-[#C5CBE0]"
            }`}
          >
            <span>{autoSave ? t.autoSaveOn : t.autoSaveOff}</span>
          </button>

          {savedFlash && (
            <span className="inline-flex h-8 items-center gap-1 rounded-lg bg-[#10B981]/20 px-2.5 text-[11px] font-bold text-[#6EE7B7]">
              <Check className="h-3.5 w-3.5" />
              <span>{pt ? "Salvo!" : "Saved!"}</span>
            </span>
          )}

          {(!autoSave || dirty) && (
            <button
              type="button"
              disabled={saving}
              onClick={() => void persistNow()}
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg bg-[#38BDF8] px-3 text-xs font-bold text-[#090B12] hover:brightness-110"
            >
              {saving ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Save className="h-3.5 w-3.5" />
              )}
              <span>{t.saveProgressBtn}</span>
            </button>
          )}

          {/* Remove from Favorites & Library in 1 Click */}
          {entry && (
            <button
              type="button"
              disabled={removing}
              onClick={async () => {
                setRemoving(true);
                try {
                  await api.libraryRemoveEntry(entry.entryKey);
                  setIsFavorite(false);
                  setListIds([]);
                  setUserRating(null);
                  setWatchStatus("plan_to");
                  setDirty(false);
                  onEntryRemoved?.(entry.entryKey);
                } finally {
                  setRemoving(false);
                }
              }}
              title={
                pt
                  ? "Remover dos favoritos e da biblioteca"
                  : "Remove from favorites & library"
              }
              className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-lg border border-red-500/35 bg-red-500/12 px-2.5 text-[11px] font-bold text-red-300 hover:bg-red-500/25 disabled:opacity-50"
            >
              {removing ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Trash2 className="h-3.5 w-3.5" />
              )}
              <span>{pt ? "Remover" : "Remove"}</span>
            </button>
          )}
        </div>
      </div>

      {/* Personal 1-10 Score + Progress / Remaining Bar */}
      {saveError && (
        <div className="mt-2 rounded-lg border border-red-500/40 bg-red-500/10 px-3 py-1.5 text-[11px] text-red-200">
          {saveError}
        </div>
      )}
      <div className="mt-3 flex flex-wrap items-center justify-between gap-3 border-t border-white/10 pt-2.5">
        <div className="flex items-center gap-1">
          <span className="mr-1 text-[11px] font-semibold text-[#9DA6C2]">
            {pt ? "Sua nota:" : "Your rating:"}
          </span>
          {[1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map((n) => (
            <button
              key={n}
              type="button"
              onClick={() => handleRatingClick(n)}
              title={`${n}/10`}
              className={`flex h-6 w-6 cursor-pointer items-center justify-center rounded font-mono text-[11px] font-bold transition-colors ${
                userRating !== null && n <= userRating
                  ? "bg-[#FBBF24] text-[#090B12]"
                  : "bg-white/[0.06] text-[#858EA8] hover:bg-white/[0.14] hover:text-white"
              }`}
            >
              {n}
            </button>
          ))}
          {userRating !== null && (
            <span className="ml-1 inline-flex items-center gap-0.5 font-mono text-xs font-bold text-[#FBBF24]">
              <Star className="h-3 w-3 fill-[#FBBF24]" />
              {userRating}/10
            </span>
          )}
        </div>

        {(completedCount > 0 || remaining !== null) && (
          <div className="flex items-center gap-2 text-xs">
            <span className="rounded-md bg-white/[0.08] px-2 py-0.5 font-mono font-semibold text-white">
              {completedCount}
              {totalCount ? ` / ${totalCount}` : ""}{" "}
              {unitLabelPlural ?? (pt ? "concluídos" : "done")}
            </span>
            {remaining !== null && (
              <span
                className={`font-semibold ${
                  remaining === 0 ? "text-[#6EE7B7]" : "text-[#FBBF24]"
                }`}
              >
                {t.remainingCount(
                  remaining,
                  unitLabelPlural ?? (pt ? "eps" : "eps"),
                )}
              </span>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
