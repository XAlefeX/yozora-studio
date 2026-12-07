<div align="center">

<img src="src-tauri/icons/128x128@2x.png" alt="Yozora Studio logo" width="96" height="96" />

# Yozora Studio 夜空

**All-in-one open-source desktop hub for Anime, Movies & TV, and Manga — built with Rust, Tauri v2, and React.**

[![CI](https://github.com/XAlefeX/yozora-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/XAlefeX/yozora-studio/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/XAlefeX/yozora-studio?include_prereleases&label=release)](https://github.com/XAlefeX/yozora-studio/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D6.svg)](#download--quick-start)

[🇺🇸 English](#english) · [🇧🇷 Ler em Português (Brasil)](#português-brasil) · [⬇️ Download Beta](https://github.com/XAlefeX/yozora-studio/releases) · [🐛 Report a Bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml)

</div>

---

## English

> [!WARNING]
> **Active Beta / Early Development (`v2.0.0-beta.1`)**
> Yozora Studio is under active development. Features work end-to-end on Windows 10/11, but edge-case bugs, broken third-party site layouts, or rough edges can still happen.
> **Download it, try it with your real library, and tell us what breaks or what is missing** by opening a [Bug Report](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml) or [Feature Request](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml).

### What Yozora Replaces

Watching seasonal anime, tracking movies/series, reading manhwa/manga with translations, managing torrent downloads, and keeping backups across PC and mobile usually means juggling five separate apps and twenty browser tabs.

Yozora combines them into a single local-first Windows desktop executable (~21 MB) powered by Rust (`librqbit` v9.1 for native BitTorrent, `ocrs` + `rten` ONNX for local speech-bubble OCR) and React 19 + Tauri v2 — with zero telemetry and zero mandatory accounts.

---

### Download & Quick Start

#### Option 1 — Prebuilt Windows Release (Windows 10 / 11 x64)

1. Go to the [Releases page](https://github.com/XAlefeX/yozora-studio/releases).
2. Download **either**:
   - `Yozora-Studio-Windows-x64-Setup.exe` — standard Windows installer (adds Start Menu shortcut & uninstaller), **or**
   - `Yozora-Studio-Windows-x64.exe` — standalone single-file portable executable (with `WebView2LoaderStatic` embedded; no extra DLL needed).
3. Run it directly.
   > **Windows SmartScreen note:** Because this is a community open-source build without a paid code-signing certificate, Windows Defender SmartScreen may show *"Windows protected your PC"* on first run. Click **More info → Run anyway** (or build directly from source below).

#### Option 2 — Build from Source

**Verified prerequisites:**
- Windows 10 or 11 (x64) with Microsoft Edge WebView2 Runtime (pre-installed on Windows 11)
- [Node.js](https://nodejs.org/) 20+ (`npm`)
- [Rust stable toolchain](https://rustup.rs/) (`cargo`, `clippy`)

```powershell
git clone https://github.com/XAlefeX/yozora-studio.git
cd yozora-studio
npm install

# Run in development mode (hot reload)
npm run tauri dev

# Build optimized standalone executable (no bundle)
npm run tauri build -- --no-bundle
```

> **Windows MinGW/GNU note:** If your cloned folder path contains spaces and you compile with the `x86_64-pc-windows-gnu` toolchain, point `CARGO_TARGET_DIR` to a space-free path before building:
> ```powershell
> $env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\yozora-target"
> npm run tauri build -- --no-bundle
> ```

---

### Features

#### 1. Anime Hub & Seasonal Tracker
- **Official metadata:** Powered by AniList GraphQL with automatic Jikan (MyAnimeList) and Kitsu fallback so catalogs and covers load even during rate limits.
- **Full PT-BR and English modes:** Toggle `PT / EN` in the top bar; titles, synopses, genres, statuses, and torrent ranking adapt automatically.
- **Air-date schedule:** Weekly seasonal airing calendar plus episode progress tracking.
- **Native P2P BitTorrent (`librqbit` v9.1):** Built-in torrent engine with sequential queue control, 1080p HEVC ranking, local folder scanning, missing-episode detection, and optional per-anime Auto-Sync.
- **Clean local scanner:** Automatically ignores non-anime folders (`Mangas`, `Filmes`, `Movies`, `Series`, `Cinema`, `CBZ`), empty directories, and standalone movie rips.

#### 2. Movies & TV Series Studio
- **IMDb / Cinemeta integration:** Browse trending, top-rated, upcoming, and recent releases with IMDb ratings, Metascore, cast, and synopses.
- **Smart release classification:** Detects 4K/1080p HEVC, flags CAM/HDTS rips, distinguishes PT-BR Dual/Dubbed audio from foreign releases, and downloads PT-BR `.srt` subtitles automatically via OpenSubtitles v3.
- **Per-season episode tracking & Auto-Sync:** Track watched episodes individually or mark entire seasons as watched, and monitor local series folders for missing aired episodes.

#### 3. Manga, Manhwa & Manhua Reader
- **Discovery feeds:** Latest Chapters, Top Today, Top Week, Top Month, New Releases, Manhwa, Manhua, Japanese Manga, Top Rated, and Classics — with multi-page navigation, genre filters, and status filters (`Ongoing`, `Completed`, `Hiatus`).
- **Cross-database alias search:** Searches alternate titles across AniList, MangaUpdates, and MangaDex (for example, searching *"I Am the Fated Villain"* automatically locates *"Me, the Heavenly Destined Villain"*).
- **Multi-source reader:** Aggregates chapters across MangaGeko, MangaVyvy, ManhuaPlus, and ManhuaUS while keeping official HD covers and synopses consistent between grid cards and detail drawers.
- **Reading modes:** Smooth **Vertical Webtoon**, **Horizontal LTR**, and **Horizontal RTL** modes with fit-to-height / fit-to-width / auto zoom controls and keyboard navigation.
- **Offline CBZ library:** Download single chapters, custom ranges (e.g. `Ch. 1–100`), or entire series in parallel as standard `.cbz` archives and read them completely offline from the Downloads or Manga tabs.
- **Persistent disk cover cache & self-healing:** Every loaded cover is cached on disk (`%APPDATA%\io.yozora.anime\cover_cache`) via the native `yozora://` protocol. Dead scanlator domains are automatically migrated or replaced with official HD covers from AniList, MangaUpdates, Kitsu, or MyAnimeList.

#### 4. Real-Time Lens-Style AI Manga Translator
- **Local neural OCR in Rust:** Uses `ocrs` + `rten` ONNX models (downloaded once automatically on first use, ~12 MB) — no Python installation required.
- **Seam-aware webtoon stitching:** Detects speech bubbles split across long vertical image slices, groups multiline dialogue accurately, and generates background-color-matched patches so translated text sits cleanly inside the bubble without giant opaque boxes.
- **Flexible translation backends:** Works out of the box with built-in free translation (PT-BR / EN), or optionally connects to your own **Google Gemini**, **OpenAI**, **DeepL**, or **LibreTranslate** API key inside the reader's translation settings.

#### 5. Personal Library, Custom Lists & Mihon / Tachiyomi Backup Importer
- **Unified tracking:** Save Favorites, watch/read status (`Watching/Reading`, `Completed`, `Plan to`, `On Hold`, `Dropped`), 1–10 personal ratings, custom notes, and custom IMDb-style lists across Anime, Movies, Series, and Manga.
- **One-click progress:** Check individual episodes/chapters, click **"Mark up to here"**, or **"Mark All Watched/Read"**.
- **Smart unread sorting:** Sort saved mangas by unread chapter count (ascending or descending) with **Pending** titles separated cleanly from **Completed** titles — and your filter/sort preferences persist across tabs and restarts.
- **Native Mihon / Tachiyomi `.tachibk` importer:** Decodes GZIP + Protobuf backups directly in Rust, preserving favorites, categories, and thousands of read chapters, then runs background official HD cover repair automatically.

#### 6. Multi-Cloud Sync & Post-Format Recovery
Every cloud upload runs a **mandatory free-space quota check** before writing, and progress updates can auto-sync whenever you favorite an item or finish a chapter/episode. You can also export/restore portable `.json.gz` local files at any time.

#### 7. Studio Customization Hub (⚙️ Settings)
Click the gear icon (`⚙️`) in the top navigation bar to customize everything without cluttering the main screens:
- **Theme:** Instant switch between **Dark (Yozora Night)** and **Light (Daylight Studio)** modes.
- **Custom Colors:** Customize accent colors independently for Anime, Movies & TV, Manga, and UI controls, plus glass surface opacity.
- **Wallpapers:** Use curated dynamic 4K wallpapers, solid backdrop, a single local image, or a multi-image local slideshow — configured **globally or per tab** (different wallpaper on Anime, Manga, Lists, etc.).
- **Download Notification Sound:** Plays a sound when any Torrent or CBZ batch download completes — choose from built-in synthesized chimes or select any local `.mp3`, `.wav`, `.ogg`, `.flac`, or `.m4a` file with volume control and preview button.
- **Folders & Cache:** Set dedicated download paths for Anime, Movies & TV, and Manga CBZ, switch UI language (`PT-BR` / `EN`), inspect/clear disk cover cache, or click **Reset All Defaults** anytime.

#### 8. Mobile Companion Sync (Kotlin / Android Ready)
Yozora includes a built-in LAN HTTP Sync Server (Settings → **Mobile (Kotlin App)**, default port `47832`) with a 6-digit pairing PIN, Bearer token auth, and bidirectional CRDT merge so a future Android/Kotlin companion app can sync watched episodes and read chapters directly over Wi-Fi. Full protocol and Kotlin DTOs are documented in [`docs/MOBILE_KOTLIN_SYNC_API.md`](docs/MOBILE_KOTLIN_SYNC_API.md).

---

### How to Configure Cloud Sync

Open **⚙️ Settings → Cloud & Backups**.

#### Easiest Option (Zero API Keys — Works in 10 Seconds)
If you already have **Google Drive for Desktop**, **Microsoft OneDrive**, **Dropbox Desktop**, or **TeraBox Desktop** installed on Windows:
1. Yozora auto-detects installed synced folders at the top of the Cloud tab (or click **Synced Folder** and pick any cloud folder).
2. Click **Connect**. Yozora checks free disk space automatically and writes `yozora-backup.json.gz` directly into your synced folder.

#### Direct Cloud API / OAuth Options

| Provider | Free Tier | Auth Method | Required Setup |
|---|---|---|---|
| **Synced Local Folder** | Depends on app | None (Local FS) | Pick your Drive/OneDrive/TeraBox/Dropbox PC folder |
| **Google Drive** | 15 GB | OAuth 2.0 (Browser) | Google Cloud Console Desktop App (`Client ID` + `Client Secret`) |
| **Microsoft OneDrive** | 5 GB | OAuth 2.0 / Local Folder | Azure App Registration (`Files.ReadWrite.AppFolder`) or PC folder |
| **Dropbox** | 2 GB | OAuth 2.0 (Browser) | Dropbox App Console (`App Key` + `App Secret`) |
| **WebDAV** (Koofr / InfiniCLOUD / Nextcloud) | 10–20 GB | Basic Auth | WebDAV URL + username + app password |
| **pCloud** | 10 GB | OAuth / Access Token | Access token (US or EU region) |
| **Yandex Disk** | 5 GB | OAuth Token | Yandex Disk OAuth token |
| **TeraBox** | 1 TB | Synced PC Folder | Select TeraBox Desktop sync folder |

#### Step-by-Step: Google Drive OAuth Setup (Avoiding Error 403 `access_denied`)

1. Open [Google Cloud Console](https://console.cloud.google.com/) and create a project (e.g., `Yozora Sync`).
2. Go to **APIs & Services → Library**, search for **Google Drive API**, and click **Enable**.
3. Go to **APIs & Services → OAuth consent screen**:
   - Choose **External**, fill in app name and your email.
   - Add scope `https://www.googleapis.com/auth/drive.appdata`.
   - **Important (prevents `Error 403: access_denied`):** Under **Test users**, click **Add Users** and add your own Gmail address!
4. Go to **APIs & Services → Credentials → Create Credentials → OAuth client ID**:
   - Application type: **Desktop app**.
   - Copy **both** the **Client ID** (`...apps.googleusercontent.com`) and the **Client Secret** (`GOCSPX-...`).
5. Paste both into Yozora (**Settings → Cloud & Backups → Google Drive**) and click **Sign in with Google**. Your default browser opens Google's official consent screen and completes the connection automatically.

---

### Architecture & Tech Stack

- **Desktop shell & backend:** Rust (Edition 2024) + [Tauri v2](https://v2.tauri.app/)
- **BitTorrent engine:** [`librqbit` v9.1](https://github.com/ikatson/rqbit) (native async Rust)
- **Local neural OCR:** [`ocrs`](https://github.com/robertknight/ocrs) + `rten` ONNX runtime
- **Frontend:** React 19, TypeScript 5.8, Vite 6, Tailwind CSS v4, Framer Motion, Lucide Icons
- **Storage:** Local-first JSON + GZIP (`%APPDATA%\io.yozora.anime`), zero external database required

```text
yozora-studio/
├── src/                    # React 19 + TypeScript UI (Anime, Cinema, Manga, Library, Settings)
├── src-tauri/src/          # Rust backend (APIs, BitTorrent, OCR, CBZ, Cloud Sync, Mobile LAN)
├── docs/                   # Mobile Kotlin Sync API v1 specification
└── .github/                # CI workflow & Bug/Feature issue templates
```

### What Yozora Does Not Do (Honest Scope & Limitations)

- **Windows-first right now:** Tested and built for Windows 10/11 x64. Linux/macOS builds are not officially verified yet.
- **No hosted media:** Yozora is a desktop client and organizer. It queries public metadata databases (AniList, MyAnimeList/Jikan, Kitsu, MangaUpdates, IMDb/Cinemeta) and external third-party reader/indexer sources; if an external site changes its HTML or goes offline, that specific source may temporarily break until updated.
- **OCR limits:** Local ONNX OCR works well on clean English/Latin manga dialogue, but heavily stylized SFX or vertical Japanese kanji without an external vision LLM key may be skipped.

### Feedback & Contributing

Found a bug, a broken cover, a Light Mode contrast glitch, or a translation edge case?
- 🐛 [Open a Bug Report](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml)
- 💡 [Request a Feature](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml)
- 🤝 See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md)

### License

Released under the [MIT License](LICENSE). You are free to use, modify, and redistribute this project with attribution.

---
---

## Português (Brasil)

> [!WARNING]
> **Projeto em Desenvolvimento — Versão Beta Pública (`v2.0.0-beta.1`)**
> O **Yozora Studio** está em desenvolvimento ativo. As principais funções já operam no Windows 10/11, mas ainda podem existir bugs pontuais, incompatibilidades com sites externos ou ajustes visuais a melhorar.
> **Baixe, teste na sua rotina real e envie seu feedback!** Qualquer erro ou sugestão ajuda muito — basta abrir um [Relato de Bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml) ou [Sugestão de Melhoria](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml).

### O que é o Yozora Studio?

O Yozora reúne em um único aplicativo desktop leve para Windows (~21 MB, feito em **Rust + Tauri v2 + React 19**) tudo que normalmente fica espalhado entre vários programas e dezenas de abas do navegador: catálogo de **Animes**, **Filmes & Séries**, leitor de **Mangás / Manhwa / Manhua** com **tradutor de balões por IA**, gerenciador **BitTorrent P2P nativo**, leitor/baixador de **CBZ offline**, listas personalizadas, importador de backup do **Mihon (`.tachibk`)** e **sincronização em nuvem**.

Tudo roda localmente no seu PC, sem telemetria e sem precisar criar conta em nenhum servidor nosso.

---

### Como Baixar e Usar

#### Opção 1 — Instalador ou Executável Pronto (Windows 10 / 11 64-bit)

1. Acesse a aba **[Releases](https://github.com/XAlefeX/yozora-studio/releases)**.
2. Baixe uma das opções:
   - `Yozora-Studio-Windows-x64-Setup.exe` — instalador oficial do Windows (recomendado, cria atalho no Menu Iniciar), **ou**
   - `Yozora-Studio-Windows-x64.exe` — versão portátil em **arquivo único** (já embute o WebView2Loader estático, não precisa de nenhuma DLL separada).
3. Execute diretamente.
   > **Aviso do Windows SmartScreen:** Como este é um projeto open-source independente sem certificado pago da Microsoft, o Windows pode exibir *"O Windows protegeu o computador"* na primeira abertura. Clique em **Mais informações → Executar assim mesmo** (ou compile direto do código-fonte abaixo).

#### Opção 2 — Compilar do Código-Fonte

**Pré-requisitos:**
- Windows 10 ou 11 (x64) com WebView2 Runtime (já vem instalado no Windows 11)
- [Node.js](https://nodejs.org/) 20+ (`npm`)
- [Rust estável](https://rustup.rs/) (`cargo` e `clippy`)

```powershell
git clone https://github.com/XAlefeX/yozora-studio.git
cd yozora-studio
npm install

# Rodar em modo desenvolvimento
npm run tauri dev

# Compilar o executável final (.exe)
npm run tauri build -- --no-bundle
```

---

### Funcionalidades Completas

#### 1. Animes & Calendário Sazonal
- **Catálogo oficial:** Integração com AniList, Jikan (MyAnimeList) e fallback automático Kitsu — capas e sinopses carregam mesmo sob limite de requisições.
- **Modo Bilíngue (`PT / EN`):** Alterne entre Português e Inglês no topo; nomes, gêneros, sinopses e prioridade de legendas se adaptam na hora.
- **Agenda Semanal:** Acompanhe lançamentos por dia da semana e episódios que faltam assistir.
- **Cliente BitTorrent P2P Embutido (`librqbit`):** Baixe episódios ou temporadas direto pelo programa, com fila inteligente, prioridade 1080p HEVC, detecção de episódios já baixados no disco e **Auto-Sync** opcional por pasta.
- **Scanner de pasta inteligente:** Ignora automaticamente pastas de `Mangas`, `Filmes`, `Séries`, pastas vazias e filmes avulsos para evitar falsos positivos na aba Downloads.

#### 2. Filmes & Séries
- **Metadados IMDb / Cinemeta:** Notas IMDb, Metascore, sinopses, elenco, lançamentos do dia, populares e por gênero/ano.
- **Detecção de qualidade e áudio:** Classifica 4K/1080p HEVC, sinaliza arquivos CAM/HDTS, identifica áudio Dual/Dublado PT-BR e baixa legendas PT-BR (`.srt`) automaticamente pelo OpenSubtitles v3.
- **Controle por temporada:** Marque episódios assistidos um a um, marque a temporada inteira com 1 clique e acompanhe episódios pendentes no disco.

#### 3. Mangás, Manhwas & Manhuas
- **Abas de descoberta:** Capítulos Recentes, Top Hoje, Top Semana, Top Mês, Novos Lançamentos, Manhwa, Manhua, Mangá JP, Melhores Notas e Clássicos, com paginação completa, filtro de gêneros e status (`Em lançamento`, `Completo`, `Hiato`).
- **Busca inteligente por nomes alternativos:** Consulta sinônimos no AniList, MangaUpdates e MangaDex para achar a obra mesmo quando o site usa outro título.
- **Múltiplas fontes integradas:** MangaGeko, MangaVyvy, ManhuaPlus e ManhuaUS, sempre priorizando capas HD e sinopses das bases oficiais.
- **3 modos de leitura:** **Vertical (Webtoon)**, **Horizontal Esquerda → Direita (LTR)** e **Horizontal Direita → Esquerda (RTL)** com ajuste automático de largura/altura e atalhos de teclado.
- **Download em lote CBZ e Leitura Offline:** Baixe 1 capítulo, um intervalo (ex.: cap. `1` ao `50`) ou a obra inteira em paralelo como arquivos `.cbz` organizados por pasta e leia sem internet.
- **Cache local de capas + auto-cura:** Todas as capas carregadas ficam salvas em cache no disco (`%APPDATA%\io.yozora.anime\cover_cache`) para carregamento instantâneo e recuperação automática quando o servidor de alguma scan sai do ar.

#### 4. Tradutor de Balões por IA (Estilo Google Lens)
- **OCR Neural Local em Rust (`ocrs` + `rten`):** Na primeira ativação, baixa automaticamente os modelos ONNX leves (~12 MB) — não precisa instalar Python nem CUDA.
- **Reconstrução limpa do balão:** Junta falas quebradas entre fatias verticais de webtoon, amostra a cor exata do fundo do balão e substitui o texto de forma natural em tempo real enquanto você rola a página.
- **Motores de tradução:** Funciona grátis direto de fábrica (PT-BR / EN) ou com sua própria chave de API (**Google Gemini**, **OpenAI**, **DeepL** ou **LibreTranslate**) nas opções do leitor.

#### 5. Biblioteca Pessoal, Listas & Importador de Backup do Mihon (`.tachibk`)
- **Favoritos e listas personalizadas:** Crie listas estilo IMDb, dê notas de 1 a 10, adicione anotações e marque capítulos/episódios lidos individualmente, *"Marcar até aqui"* ou *"Marcar todos"*.
- **Ordenação inteligente por não lidos:** Organize sua biblioteca por quantidade de capítulos não lidos (crescente ou decrescente) mantendo obras pendentes separadas das já concluídas, com suas preferências sempre salvas.
- **Importador nativo do Mihon / Tachiyomi (`.tachibk`):** Lê arquivos `.tachibk` (GZIP + Protobuf) direto em Rust preservando favoritos, categorias e histórico exato de capítulos lidos, e repara automaticamente capas antigas para capas HD oficiais em segundo plano.

#### 6. Personalização Completa (Engrenagem ⚙️ Configurações)
Clique no ícone de engrenagem (`⚙️`) na barra superior para acessar todas as opções sem poluir a tela principal:
- **Tema Claro (Daylight Studio) e Escuro (Yozora Night):** Troca instantânea com contraste ajustado em toda a interface.
- **Cores Personalizadas:** Escolha as cores de destaque de cada seção (Animes, Filmes & Séries, Mangás e Interface) ou restaure o padrão com 1 clique.
- **Papéis de Parede (Wallpapers):** Use os wallpapers 4K dinâmicos do app, cor sólida, uma imagem local ou um slideshow com várias imagens — configurado **globalmente ou diferente para cada aba**.
- **Notificação Sonora de Download:** Escolha um toque embutido ou qualquer arquivo de áudio do seu PC (`.mp3`, `.wav`, `.ogg`, `.flac`, `.m4a`) para tocar sempre que um download Torrent ou lote CBZ terminar, com ajuste de volume e botão de teste.
- **Pastas & Cache:** Configure pastas separadas de download para Animes, Filmes & Séries e Mangás (CBZ), limpe o cache de capas ou altere o idioma.

#### 7. Sincronização com Celular (Preparado para App Android / Kotlin)
Em **⚙️ Configurações → Celular (App Kotlin)** você pode ligar o servidor local de sincronia na rede Wi-Fi (porta `47832`) com PIN de 6 dígitos e merge bidirecional sem perda de dados. Veja a especificação completa dos endpoints e modelos Kotlin em [`docs/MOBILE_KOTLIN_SYNC_API.md`](docs/MOBILE_KOTLIN_SYNC_API.md).

---

### Como Configurar Backup e Sincronização em Nuvem

Abra **⚙️ Configurações → Nuvem & Backups**. Antes de qualquer upload, o Yozora **sempre verifica se há espaço livre disponível** na nuvem ou pasta conectada. Você também pode ativar o salvamento automático e exportar/restaurar arquivos `.json.gz` locais caso formate o PC.

#### Jeito Mais Fácil (Zero API — Funciona em 10 Segundos)
Se você já usa o aplicativo oficial no Windows do **Google Drive para Computador**, **OneDrive**, **Dropbox** ou **TeraBox Desktop**:
1. O Yozora detecta automaticamente a pasta sincronizada no seu PC (ou clique em **Pasta Sincronizada** e escolha a pasta desejada).
2. Clique em **Conectar**. O backup compactado `yozora-backup.json.gz` passa a sincronizar automaticamente com sua conta sem precisar criar nenhuma chave de API.

#### Como Conectar Google Drive por OAuth 2.0 (Sem cair no Erro 403 `access_denied`)
1. Acesse o [Google Cloud Console](https://console.cloud.google.com/) e crie um projeto (ex.: `Yozora Sync`).
2. Em **APIs e serviços → Biblioteca**, pesquise **Google Drive API** e clique em **Ativar**.
3. Em **APIs e serviços → Tela de permissão OAuth**:
   - Escolha **Externo**, coloque o nome do app e seu e-mail.
   - Adicione o escopo `https://www.googleapis.com/auth/drive.appdata`.
   - **Passo essencial (evita o Erro 403 `access_denied`):** Na seção **Usuários de teste (Test users)**, clique em **Adicionar usuários** e coloque o seu próprio e-mail do Google!
4. Em **Credenciais → Criar credenciais → ID do cliente OAuth**:
   - Tipo de aplicativo: **App para computador (Desktop app)**.
   - Copie o **ID do cliente** (`...apps.googleusercontent.com`) **e também** a **Chave secreta do cliente** (`GOCSPX-...`).
5. Cole ambos em **⚙️ Configurações → Nuvem & Backups → Google Drive** e clique em **Entrar com Google**. O navegador padrão abrirá a tela oficial do Google para concluir o login.

#### Outros Provedores Suportados
- **Microsoft OneDrive (5 GB grátis):** Pasta nativa do OneDrive no Windows ou OAuth via Azure App Registration.
- **Dropbox (2 GB grátis):** App Console do Dropbox (`App Key` + `App Secret`) ou pasta sincronizada.
- **WebDAV (Koofr 10 GB / InfiniCLOUD 20 GB / Nextcloud / OwnCloud):** URL WebDAV + usuário + senha de aplicativo.
- **pCloud (10 GB grátis)** e **Yandex Disk (5 GB grátis):** Token de acesso direto.
- **TeraBox (1 TB grátis):** Modo pasta sincronizada via TeraBox Desktop.

---

### Como Ajudar nos Testes & Feedback

Como o projeto ainda está em fase **Beta**, qualquer teste ajuda demais! Você pode contribuir mesmo sem saber programar:
1. Baixe a última versão em [Releases](https://github.com/XAlefeX/yozora-studio/releases).
2. Teste as abas de Animes, Filmes & Séries, Mangás, o Tradutor IA, o Tema Claro/Escuro e a importação de backups.
3. Encontrou algum bug ou teve alguma ideia legal?
   - 🐛 [Relatar um Bug aqui](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml)
   - 💡 [Enviar uma Sugestão aqui](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml)
   - ⭐ Se curtiu o projeto, deixe uma **Star** no topo da página para apoiar o desenvolvimento!

### Licença

Distribuído sob a **Licença MIT** — veja o arquivo [`LICENSE`](LICENSE) para detalhes.
