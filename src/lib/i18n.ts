export type AppLanguage = "pt-BR" | "en";

const GENRE_PT_TO_EN: Record<string, string> = {
  Ação: "Action",
  Aventura: "Adventure",
  Comédia: "Comedy",
  Drama: "Drama",
  Ecchi: "Ecchi",
  Fantasia: "Fantasy",
  Terror: "Horror",
  "Garotas Mágicas": "Mahou Shoujo",
  Mecha: "Mecha",
  Música: "Music",
  Mistério: "Mystery",
  Psicológico: "Psychological",
  Romance: "Romance",
  "Ficção Científica": "Sci-Fi",
  Cotidiano: "Slice of Life",
  Esportes: "Sports",
  Sobrenatural: "Supernatural",
  Suspense: "Thriller",
};

const WEEKDAY_PT_TO_EN: Record<string, string> = {
  "Segunda-feira": "Monday",
  "Terça-feira": "Tuesday",
  "Quarta-feira": "Wednesday",
  "Quinta-feira": "Thursday",
  "Sexta-feira": "Friday",
  Sábado: "Saturday",
  Domingo: "Sunday",
};

export function localizeGenre(genrePt: string, lang: AppLanguage): string {
  if (lang === "pt-BR") return genrePt;
  return GENRE_PT_TO_EN[genrePt] || genrePt;
}

export function localizeStatus(statusPt: string, lang: AppLanguage): string {
  if (lang === "pt-BR") return statusPt;
  switch (statusPt) {
    case "Em lançamento":
      return "Airing";
    case "Completo":
      return "Completed";
    case "Em breve":
      return "Upcoming";
    case "Hiato":
      return "On Hiatus";
    case "Cancelado":
      return "Cancelled";
    case "Destaque":
      return "Featured";
    default:
      return statusPt;
  }
}

export function localizeFormat(formatPt: string, lang: AppLanguage): string {
  if (lang === "pt-BR") return formatPt;
  switch (formatPt) {
    case "Série TV":
      return "TV Series";
    case "TV Curta":
      return "TV Short";
    case "Filme":
      return "Movie";
    case "Especial":
      return "Special";
    case "Clipe":
      return "Music";
    default:
      return formatPt;
  }
}

export function localizeSeasonLabel(
  seasonLabelPt: string | null,
  lang: AppLanguage,
): string | null {
  if (!seasonLabelPt || lang === "pt-BR") return seasonLabelPt;
  return seasonLabelPt
    .replace("Inverno", "Winter")
    .replace("Primavera", "Spring")
    .replace("Verão", "Summer")
    .replace("Outono", "Fall");
}

export function localizeWeekday(
  weekdayPt: string | null,
  lang: AppLanguage,
): string | null {
  if (!weekdayPt || lang === "pt-BR") return weekdayPt;
  return WEEKDAY_PT_TO_EN[weekdayPt] || weekdayPt;
}

export function localizeSource(
  sourcePt: string | null,
  lang: AppLanguage,
): string | null {
  if (!sourcePt || lang === "pt-BR") return sourcePt;
  switch (sourcePt) {
    case "Obra Original":
      return "Original";
    case "Mangá":
      return "Manga";
    case "Jogo":
      return "Video Game";
    case "Manhwa / HQ":
      return "Manhwa / Comic";
    default:
      return sourcePt;
  }
}

export function localizeSystemListName(
  list: { id: string; name: string; system?: boolean },
  lang: AppLanguage,
): string {
  if (!list.system || lang === "pt-BR") return list.name;
  switch (list.id) {
    case "favorites":
      return "Favorites";
    case "in_progress":
      return "Watching / Reading";
    case "completed":
      return "Completed";
    case "watchlist":
      return "Plan to Watch / Read";
    default:
      return list.name;
  }
}

export function localizeMediaKind(kind: string, lang: AppLanguage): string {
  const pt = lang === "pt-BR";
  switch (kind) {
    case "anime":
      return "Anime";
    case "movie":
      return pt ? "Filme" : "Movie";
    case "series":
      return pt ? "Série" : "Series";
    case "manga":
      return pt ? "Mangá" : "Manga";
    default:
      return kind;
  }
}

export function uiCopy(lang: AppLanguage) {
  const pt = lang === "pt-BR";
  return {
    navExplore: pt ? "Animes" : "Anime",
    navCinema: pt ? "Filmes & Séries" : "Movies & TV",
    navManga: pt ? "Mangás" : "Manga",
    navLibrary: pt ? "Listas" : "Lists",
    navSchedule: pt ? "Agenda" : "Schedule",
    navDownloads: pt ? "Downloads" : "Downloads",
    searchPlaceholder: pt
      ? "Buscar anime em português, inglês ou japonês..."
      : "Search anime in English, Japanese, or Portuguese...",
    searchCinemaPlaceholder: pt
      ? "Buscar filmes ou séries no IMDb (ex: Interestelar, Breaking Bad, Duna)..."
      : "Search movies or series on IMDb (e.g., Interstellar, Breaking Bad, Dune)...",
    searchMangaPlaceholder: pt
      ? "Buscar mangás, manhwas ou manhuas (ex: Solo Leveling, Martial Peak, Berserk)..."
      : "Search manga, manhwa, or manhua (e.g., Solo Leveling, Martial Peak, Berserk)...",
    searchLibraryPlaceholder: pt
      ? "Filtrar seus favoritos, listas, mangás importados do Mihon..."
      : "Filter your favorites, lists, and Mihon imported manga...",
    livingCoversOn: pt ? "Capas Vivas ON" : "Live Covers ON",
    livingCoversOff: pt ? "Capas Vivas OFF" : "Live Covers OFF",
    livingCoversToggleTitle: pt
      ? "Ativar ou desativar animações cinematográficas nas capas (Animes, Filmes, Séries e Mangás)"
      : "Toggle living animated covers across Anime, Movies, Series, and Manga",
    clearSearch: pt ? "Limpar busca" : "Clear search",
    prevWallpaper: pt ? "Plano de fundo anterior" : "Previous wallpaper",
    nextWallpaper: pt ? "Próximo plano de fundo" : "Next wallpaper",
    openWallpaperAnime: pt
      ? "Abrir título deste plano de fundo"
      : "Open title from this wallpaper",
    navAriaLabel: pt ? "Navegação principal" : "Main navigation",
    errorTitle: pt ? "Erro" : "Error",
    notReleasedBadge: pt ? "Ainda vai lançar" : "Not Released Yet",
    notReleasedShort: pt ? "Vai lançar" : "Coming Soon",
    notReleasedAnimeDesc: pt
      ? "Este anime ainda não estreou. Os episódios serão liberados aqui assim que o lançamento oficial começar."
      : "This anime has not aired yet. Episodes will appear here automatically once it premieres.",
    notReleasedCinemaDesc: (isSeries: boolean) =>
      pt
        ? isSeries
          ? "Esta série ainda não estreou oficialmente. Assim que os episódios começarem a sair, os downloads aparecerão aqui."
          : "Este filme ainda não foi lançado oficialmente. Os downloads em qualidade oficial serão liberados após a estreia."
        : isSeries
          ? "This series has not premiered yet. Downloads will appear here as soon as episodes begin airing."
          : "This movie has not been released yet. Official-quality downloads will become available after premiere.",
    pageLabel: (p: number) => (pt ? `Página ${p}` : `Page ${p}`),
    prevPage: pt ? "Anterior" : "Previous",
    nextPage: pt ? "Próxima" : "Next",
    olderUploadsHint: pt
      ? "Navegue pelas páginas para ver uploads mais antigos"
      : "Browse pages to explore older uploads",
    scheduleFilterPlaceholder: pt
      ? "Filtrar por título, gênero ou episódio..."
      : "Filter by title, genre, or episode...",
    imdbLinkLabel: pt ? "IMDb PT" : "IMDb",
    cinemaSourcesLine: pt
      ? "ApacheTorrents · BaixeTorrentHD · StarckFilmes · TorrentFilmesHD · BTDig · BluDV / Comando · YTS / EZTV"
      : "YTS · EZTV · RARBG · 1337x · TorrentGalaxy · ApiBay · BTDig (English Audio Priority)",
    pauseWallpaper: pt
      ? "Pausar troca automática de fundo"
      : "Pause wallpaper slideshow",
    resumeWallpaper: pt
      ? "Retomar troca automática de fundo"
      : "Resume wallpaper slideshow",
    langToggleTitle: pt
      ? "Alternar idioma do aplicativo e das sinopses (PT-BR / EN)"
      : "Switch app & synopsis language (PT-BR / EN)",

    // Hero & Cards
    featuredBadge: pt ? "Destaque" : "Featured",
    episodesAndDownloads: pt ? "Episódios e Downloads" : "Episodes & Downloads",
    downloadSeason: pt ? "Baixar Temporada" : "Download Season",
    watchTrailer: pt ? "Trailer" : "Trailer",
    downloadCardAction: pt ? "Baixar" : "Download",
    episodesShort: pt ? "eps" : "eps",

    // Explore Feeds
    feedTrending: pt ? "Em Alta" : "Trending",
    feedRecentEpisodes: pt ? "EP Lançados (Hoje)" : "Aired Today",
    feedCurrentSeason: pt ? "Temporada Atual" : "Current Season",
    feedUpcoming: pt ? "Próximas Estreias" : "Upcoming",
    feedTopRated: pt ? "Melhores Avaliados" : "Top Rated",
    feedPopular: pt ? "Clássicos e Populares" : "Classics & Popular",
    feedCustomSeason: pt ? "Por Estação / Ano" : "By Season / Year",
    allGenres: pt ? "Todos os gêneros" : "All genres",
    titlesCount: (n: number) => (pt ? `${n} títulos` : `${n} titles`),
    loadMore: pt ? "Carregar mais animes" : "Load more anime",
    loadingMore: pt ? "Carregando mais animes..." : "Loading more anime...",
    emptyCatalog: pt
      ? "Nenhum anime encontrado para essa combinação de busca e filtros."
      : "No anime found for this search and filter combination.",

    // Anime Hub Modal
    syncAgain: pt ? "Sincronizar novamente" : "Sync again",
    close: pt ? "Fechar" : "Close",
    episodesTotal: (n: number) => (pt ? `${n} episódios` : `${n} episodes`),
    sourcePrefix: pt ? "Fonte:" : "Source:",
    nextEpisodeBanner: (ep: number | null, day: string, clock: string) =>
      pt
        ? `Próximo episódio ${ep ?? ""}: ${day} às ${clock}`
        : `Next episode ${ep ?? ""}: ${day} at ${clock}`,
    downloadMissingCta: (missingCount: number) =>
      pt
        ? `Completar Pasta (${missingCount} EP faltando)`
        : `Complete Folder (${missingCount} missing EP)`,
    downloadFullCta: pt
      ? "Baixar Temporada Completa"
      : "Download Full Season",
    preparingFolder: pt
      ? "Verificando pasta e enfileirando em ordem..."
      : "Scanning folder and queueing in order...",
    autoDownloadToggleOn: pt
      ? "Download Automático Ativo"
      : "Auto-Download Enabled",
    autoDownloadToggleOff: pt
      ? "Ativar Download Automático"
      : "Enable Auto-Download",
    folderStatusSummary: (have: number, missing: number) =>
      pt
        ? `Na pasta: ${have} EP já baixado(s) · ${
            missing > 0 ? `Faltam ${missing} EP` : "Pasta completa até o momento"
          }`
        : `In folder: ${have} EP downloaded · ${
            missing > 0 ? `${missing} EP missing` : "Up to date"
          }`,
    relatedSeasons: pt
      ? "Temporadas e Filmes Relacionados"
      : "Related Seasons & Movies",
    availableDownloads: pt ? "Downloads Disponíveis" : "Available Downloads",
    downloadsSubtitle: pt
      ? "Prioridade automática 1080p HEVC → 1080p · Apenas 1 download por vez na fila"
      : "Auto-prefers 1080p HEVC → 1080p · Strictly 1 active download at a time",
    autoQualityLabel: pt
      ? "Automático (1080p HEVC → 1080p)"
      : "Auto (1080p HEVC → 1080p)",
    tabAll: pt ? "Tudo junto" : "All sources",
    tabDirectEpisodes: (n: number) =>
      pt ? `Episódios (${n})` : `Episodes (${n})`,
    tabTorrents: (n: number) => `Nyaa / P2P (${n})`,
    filterEpisodePlaceholder: pt
      ? "Filtrar episódio (ex: 01, 12, pacote)..."
      : "Filter episode (e.g., 01, 12, batch)...",
    qualityPrefix: pt ? "Qualidade:" : "Quality:",
    prioritizePtBr: (n: number) =>
      pt ? `Priorizar PT-BR (${n})` : `Prioritize EN Dub / Sub (${n})`,
    syncingTorrents: pt
      ? "Sincronizando episódios e verificando o que já existe na sua pasta..."
      : "Syncing episodes and checking files already in your folder...",
    directDownloadPt: pt
      ? "Download direto · Entra na fila sequencial"
      : "Direct download · Joins sequential queue",
    releasingLink: (s: number) =>
      pt ? `Liberando (${s}s)` : `Unlocking (${s}s)`,
    fullPackBadge: pt ? "Pacote Completo" : "Full Batch",
    downloadInApp: pt ? "Baixar no App" : "Download in App",
    charactersTitle: pt
      ? "Personagens e Vozes Originais"
      : "Characters & Voice Cast",
    recommendationsTitle: pt
      ? "Obras Recomendadas"
      : "Recommended Anime",

    // Schedule View
    scheduleTitle: pt ? "Agenda de Lançamentos" : "Release Schedule",
    scheduleSub: pt
      ? "Horários de animes (BRT) e datas oficiais dos próximos episódios de séries e estreias de filmes"
      : "Weekly anime times (BRT) plus official upcoming TV series episodes and movie premieres",
    scheduleTabAnime: pt ? "Animes da Semana" : "Weekly Anime",
    scheduleTabSeries: pt ? "Próximos Episódios (Séries)" : "Upcoming TV Episodes",
    scheduleTabMovies: pt ? "Próximos Filmes" : "Upcoming Movies",
    refreshSchedule: pt ? "Atualizar grade" : "Refresh schedule",
    wholeWeek: pt ? "Semana inteira" : "Full week",
    todayBadge: pt ? "Hoje" : "Today",
    airingTodayBadge: pt ? "Exibindo Hoje" : "Airing Today",

    // Downloads & Smart Library Folder View
    downloadsTitle: pt
      ? "Downloads e Pastas de Animes"
      : "Downloads & Anime Folders",
    downloadsSub: pt
      ? "1 download por vez (1080p HEVC → 1080p) · Reconhece automaticamente animes e episódios na sua pasta"
      : "1 download at a time (1080p HEVC → 1080p) · Automatically recognizes anime & episodes in your folder",
    chooseDefaultFolder: pt
      ? "Escolher Pasta de Animes"
      : "Choose Anime Folder",
    scanFoldersBtn: pt
      ? "Escanear Pasta e Completar"
      : "Scan Folder & Sync",
    librarySectionTitle: pt
      ? "Pastas de Animes Detectadas no Disco"
      : "Detected Anime Folders on Disk",
    seriesLibrarySectionTitle: pt
      ? "Séries Acompanhadas no Disco (Download Automático)"
      : "Tracked TV Series Folders (Auto-Download)",
    seriesLibraryEmptyHint: pt
      ? "Abra qualquer série na aba Filmes & Séries e ative \"Download Automático\" para criar a pasta e acompanhar os próximos episódios sozinho."
      : "Open any TV series in Movies & TV and enable \"Auto-Download\" to create its folder and track new episodes automatically.",
    libraryEmptyHint: pt
      ? "Nenhuma subpasta de anime encontrada ainda na pasta padrão. Escolha sua pasta de Animes acima ou baixe qualquer anime para começar."
      : "No anime subfolders detected in the default directory yet. Choose your Anime folder above or start a download.",
    completeMissingBtn: (n: number) =>
      pt ? `Baixar ${n} Faltante(s)` : `Download ${n} Missing`,
    upToDateBadge: pt ? "Em dia" : "Up to date",
    queuePositionBadge: (pos: number) =>
      pt ? `Na fila #${pos}` : `Queued #${pos}`,
    downloadingSingleBadge: pt ? "Baixando agora" : "Downloading now",
    pausedBadge: pt ? "Pausado" : "Paused",
    completedBadge: pt ? "Concluído" : "Completed",
    connectingPeersBadge: pt ? "Conectando" : "Connecting",
    errorBadge: pt ? "Erro" : "Error",
    downloadNowBtn: pt ? "Baixar agora" : "Download now",
    pauseBtn: pt ? "Pausar" : "Pause",
    openFolderBtn: pt ? "Pasta" : "Folder",
    emptyQueueTitle: pt ? "Fila de downloads vazia" : "Download queue is empty",
    emptyQueueDesc: pt
      ? "Ao baixar uma temporada, os episódios entram em ordem (EP 01, EP 02...) e baixam 1 por vez automaticamente."
      : "When downloading a season, episodes queue in order (EP 01, EP 02...) and download strictly 1 at a time.",

    // Cinema (Movies & Series IMDb)
    cinemaFeedReleases: pt ? "Lançamentos" : "New Releases",
    cinemaFeedRecentAired: pt ? "EP do Dia (Séries)" : "Aired Today (TV)",
    cinemaFeedMoviesPopular: pt ? "Filmes em Alta" : "Trending Movies",
    cinemaFeedSeriesPopular: pt ? "Séries em Alta" : "Trending Series",
    cinemaFeedMoviesTop: pt ? "Top IMDb Filmes" : "Top IMDb Movies",
    cinemaFeedSeriesTop: pt ? "Top IMDb Séries" : "Top IMDb Series",
    cinemaFeedRecentUploads: pt ? "Uploads Recentes" : "Recent Uploads",
    cinemaAllSites: pt ? "Todos os Sites" : "All Sites",
    cinemaMovieTag: pt ? "Filme" : "Movie",
    cinemaSeriesTag: pt ? "Série" : "Series",
    cinemaDetailsCta: pt
      ? "Qualidade, IMDb e Downloads"
      : "Quality, IMDb & Downloads",
    cinemaHideCam: pt ? "Ocultar CAM / Cinema" : "Hide CAM / TS",
    cinemaFilterAll: pt ? "Todas as fontes" : "All sources",
    cinemaFilterPtAudio: pt ? "Dublado / Dual PT-BR" : "English Audio / Dual",
    cinemaFilterSubbed: pt
      ? "Legendado / Original (+ .srt)"
      : "Foreign Audio (+ EN .srt)",
    cinemaAutoSubLabel: pt
      ? "Baixar legenda PT-BR (.srt) automática quando legendado"
      : "Auto-download English (.srt) subtitle for foreign audio",
    cinemaSubOnlyBtn: pt
      ? "Só Legenda PT-BR (.srt)"
      : "English Subtitle Only (.srt)",
    cinemaReviewsTitle: pt
      ? "Avaliações e Comentários no IMDb"
      : "IMDb User Reviews & Ratings",
    cinemaCastTitle: pt ? "Elenco Principal" : "Top Cast",
    cinemaSequelsTitle: pt ? "Sequências e Franquia" : "Sequels & Franchise",
    cinemaEpisodesTitle: pt
      ? "Escolher Temporada e Episódio"
      : "Select Season & Episode",
    cinemaSeasonTab: (n: number) => (pt ? `${n}ª Temporada` : `Season ${n}`),
    cinemaFullSeasonBtn: pt
      ? "Temporada Completa (Pacote)"
      : "Full Season (Pack)",
    cinemaFullSeasonShort: (n: number) =>
      pt ? `${n}ª Temporada Completa` : `Season ${n} Complete`,
    cinemaSeasonEpisodeShort: (s: number, e: number) =>
      pt
        ? `${s}ª Temporada · Ep ${String(e).padStart(2, "0")}`
        : `Season ${s} · Ep ${String(e).padStart(2, "0")}`,
    cinemaSearchingTorrents: pt
      ? "Verificando fontes torrent PT-BR e internacionais (Oficial vs CAM)..."
      : "Checking English & international torrent sources (Official vs CAM)...",
    cinemaSeriesCompleteBtn: (missing: number, season: number) =>
      pt
        ? `Completar ${season}ª Temp (${missing} EP faltando)`
        : `Complete Season ${season} (${missing} EP missing)`,
    cinemaSeriesDownloadSeasonBtn: (season: number) =>
      pt ? `Baixar ${season}ª Temporada na Pasta` : `Download Season ${season} to Folder`,
    cinemaSeriesFolderSummary: (season: number, have: number, missing: number) =>
      pt
        ? `Pasta ${season}ª Temp: ${have} EP no disco · ${
            missing > 0 ? `Faltam ${missing} EP` : "Em dia até o momento"
          }`
        : `Season ${season} folder: ${have} EP on disk · ${
            missing > 0 ? `${missing} EP missing` : "Up to date"
          }`,
    cinemaVotesLabel: (n: number) =>
      pt
        ? `${n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1_000 ? `${Math.round(n / 1_000)} mil` : n} votos`
        : `${n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1_000 ? `${Math.round(n / 1_000)}K` : n} votes`,

    // Manga / Manhwa / Manhua + Reader + OCR + Library + Cloud
    mangaFeedLatest: pt ? "Capítulos Recentes" : "Latest Chapters",
    mangaFeedTopToday: pt ? "Top Hoje" : "Top Today",
    mangaFeedTopWeek: pt ? "Top Semana" : "Top Week",
    mangaFeedTopMonth: pt ? "Top Mês" : "Top Month",
    mangaFeedNewReleases: pt ? "Novos Lançamentos" : "New Releases",
    mangaFeedTrending: pt ? "Em Alta" : "Trending",
    mangaFeedManhwa: "Manhwa",
    mangaFeedManhua: "Manhua",
    mangaFeedJapan: pt ? "Mangá JP" : "JP Manga",
    mangaFeedTop: pt ? "Melhores Notas" : "Top Rated",
    mangaFeedPopular: pt ? "Clássicos" : "Popular",
    mangaFeedReleasing: pt ? "Em Lançamento" : "Ongoing",
    mangaReadNow: pt ? "Ler Agora" : "Read Now",
    mangaContinueRead: pt ? "Continuar Leitura" : "Continue Reading",
    mangaDownloadCbz: pt ? "Baixar CBZ" : "Download CBZ",
    mangaSourcesPriority: pt
      ? "Prioridade: MangaGeko → MangaVyvy → ManhuaPlus → ManhuaUS"
      : "Priority: MangaGeko → MangaVyvy → ManhuaPlus → ManhuaUS",
    mangaReaderVertical: pt ? "Vertical (Long Strip)" : "Vertical Strip",
    mangaReaderHorizLtr: pt ? "Horizontal (Esq → Dir)" : "Horizontal (LTR)",
    mangaReaderHorizRtl: pt ? "Horizontal Mangá (Dir → Esq)" : "Horizontal Manga (RTL)",
    mangaAutoTranslateOn: pt ? "Auto-Traduzir PT-BR ON" : "Auto-Translate PT-BR ON",
    mangaAutoTranslateOff: pt ? "Auto-Traduzir ao Rolar" : "Auto-Translate Scroll",
    mangaTranslatePage: pt ? "Traduzir Balões (IA)" : "Translate Bubbles (AI)",
    mangaShowOriginal: pt ? "Original (EN)" : "Original (EN)",
    mangaShowTranslated: pt ? "Traduzido (PT-BR)" : "Translated (PT-BR)",
    favoriteAdd: pt ? "Favoritar" : "Favorite",
    favoriteActive: pt ? "Favoritado" : "Favorited",
    markAllWatched: pt ? "Marcar Tudo Assistido" : "Mark All Watched",
    markAllRead: pt ? "Marcar Todos Lidos" : "Mark All Read",
    markUpToHere: pt ? "Marcar até aqui" : "Mark up to here",
    autoSaveOn: pt ? "Salvamento Automático ON" : "Auto-Save ON",
    autoSaveOff: pt ? "Modo Manual (Salvar)" : "Manual Save Mode",
    saveProgressBtn: pt ? "Salvar Progresso" : "Save Progress",
    remainingCount: (n: number, unit: string) =>
      pt
        ? n > 0
          ? `Faltam ${n} ${unit}`
          : "Tudo concluído!"
        : n > 0
          ? `${n} ${unit} remaining`
          : "All completed!",
    statusWatching: pt ? "Assistindo / Lendo" : "Watching / Reading",
    statusCompleted: pt ? "Concluído" : "Completed",
    statusPlanTo: pt ? "Quero Ver / Ler" : "Plan to Watch / Read",
    statusOnHold: pt ? "Em Pausa" : "On Hold",
    statusDropped: pt ? "Abandonado" : "Dropped",
  };
}
