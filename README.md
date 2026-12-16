<div align="center">

<img src="src-tauri/icons/128x128@2x.png" alt="Yozora" width="96" height="96" />

# Yozora Studio 夜空

**Animes, filmes, séries e mangás num app só para Windows — assista, leia, traduza e acompanhe tudo.**<br/>
**Anime, Movies & TV and Manga in one Windows app — watch, stream, read, translate and track.**

[![Versão](https://img.shields.io/github/v/release/XAlefeX/yozora-studio?label=vers%C3%A3o&color=FF2E63)](https://github.com/XAlefeX/yozora-studio/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/XAlefeX/yozora-studio/total?color=38BDF8)](https://github.com/XAlefeX/yozora-studio/releases)
[![CI](https://github.com/XAlefeX/yozora-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/XAlefeX/yozora-studio/actions/workflows/ci.yml)
[![Licença: MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-10B981.svg)](LICENSE)
[![Windows 10/11 x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078D6.svg)](#️-baixar-e-instalar)
[![Rust + Tauri v2](https://img.shields.io/badge/Rust-Tauri%20v2-F59E0B.svg)](https://v2.tauri.app/)

### [⬇️ Baixar a última versão](https://github.com/XAlefeX/yozora-studio/releases/latest)

[🇧🇷 Português](#-português-brasil) · [🇺🇸 English](#-english) · [📝 O que mudou](CHANGELOG.md) · [🐛 Relatar bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml)

<img src="docs/screenshots/anime.webp" alt="Aba Anime: destaque da temporada e animes em alta" width="100%" />

</div>

<table>
  <tr>
    <td width="33%"><img src="docs/screenshots/movies-tv.webp" alt="Filmes e Séries com notas do IMDb" /></td>
    <td width="33%"><img src="docs/screenshots/manga.webp" alt="Mangás: top do dia no MangaGeko com tradutor de balões" /></td>
    <td width="33%"><img src="docs/screenshots/settings.webp" alt="Configurações: tema, cores e efeitos" /></td>
  </tr>
  <tr>
    <td align="center"><b>Filmes & Séries</b><br/><sub>lançamentos com nota IMDb e Metascore</sub></td>
    <td align="center"><b>Mangás</b><br/><sub>top do dia, várias fontes e tradutor de balões</sub></td>
    <td align="center"><b>Configurações</b><br/><sub>tema, cores por seção, papéis de parede</sub></td>
  </tr>
</table>

---

## 🇧🇷 Português (Brasil)

> **Novo na 2.1:** player embutido, assistir sem baixar, pacotes de episódios em ordem, "Continuar assistindo" no segundo exato, tradutor de mangá com Google Lens e atualização automática. **2.1.1:** filmes e séries com dublado/dual áudio sempre primeiro e muito mais versões dubladas encontradas. [Veja tudo o que mudou](CHANGELOG.md).

### O que é o Yozora?

O Yozora junta num app só, para Windows, o que normalmente pede cinco programas e vinte abas abertas: acompanhar a temporada de animes, achar filmes e séries, ler mangá, manhwa e manhua com tradução, assistir, baixar e guardar o progresso de tudo.

É **gratuito e de código aberto (MIT)**, roda no seu PC, **sem conta obrigatória e sem telemetria**.

### ⬇️ Baixar e instalar

1. Abra a **[última versão em Releases](https://github.com/XAlefeX/yozora-studio/releases/latest)** e baixe o pacote completo **`Yozora-Anime-v…-win-x64.zip`** (o número é a versão).
2. Extraia numa pasta sua, por exemplo `C:\Yozora` ou `Documentos\Yozora`. Evite *Arquivos de Programas*: o atualizador precisa gravar na pasta do app.
3. Abra **`Yozora Anime.exe`**. Deixe `libmpv-2.dll` e `WebView2Loader.dll` na mesma pasta (o player usa o `libmpv-2.dll`).
4. Se aparecer **"O Windows protegeu o computador"** (SmartScreen), clique em **Mais informações → Executar assim mesmo**. O aviso aparece porque o executável não tem certificado pago; o código está todo aqui e os hashes SHA-256 estão no `SHA256SUMS.txt` da release.

| | |
|---|---|
| **Sistema** | Windows 10 ou 11, 64 bits |
| **Precisa de** | WebView2 (já vem no Windows 11) e placa de vídeo com DirectX 11 |
| **Atualizações** | o app avisa quando sai versão nova, mostra o que mudou e baixa só os arquivos que mudaram |
| **Seus dados** | `%APPDATA%\io.yozora.anime` (listas, progresso, configurações e log) |

### ✨ O que ele faz

#### 🎬 Player embutido
- Assista **dentro do Yozora**, sem instalar nenhum player: motor do **mpv**, legendas ASS com estilo, HEVC 10-bit e aceleração pela placa de vídeo.
- **Botão direito no vídeo:** legendas (tamanho e atraso), áudio (atraso), **Anime4K** (12 modos A/B/C), cores, deband, desentrelaçar, velocidade, proporção e tela cheia.
- Áudio e legenda escolhidos sozinhos: **português primeiro, depois inglês**.
- **Pular abertura** (pelos capítulos do arquivo ou pelo AniSkip) e **próximo episódio** automático.
- Barra de tempo sem piscar: a bolinha vai para onde você soltar e fica lá até o vídeo chegar.

#### 📡 Assistir sem baixar
- Streaming direto do torrent: começa em segundos e guarda o episódio **só na memória RAM** quando cabe (nada no disco), baixando apenas alguns minutos à frente.
- **Pacotes completos** (temporada inteira ou série com mais de 200 episódios): o Yozora lê a lista de arquivos e monta os episódios **em ordem** — temporada, depois episódio, ordem natural quando não há número, aberturas, encerramentos e OVAs no fim. Escolha **"Começar do 1"** ou **"Continuar"**, e o próximo episódio vem do mesmo pacote.
- **Manter na biblioteca:** ao fechar o player, o episódio vai para a pasta do anime.

#### ⏯️ Continuar assistindo
- Guarda o **segundo exato** em que você parou, mesmo se fechar o app. Animes aparecem no Explorar; filmes e séries no Cinema, cada um na sua aba.

#### 🌸 Animes
- Temporada atual, em alta, lançados hoje, próximos, mais bem avaliados, clássicos e qualquer temporada ou ano (AniList, MyAnimeList e Kitsu), com filtro de gênero.
- **Agenda semanal** com horário de Brasília.
- Busca de torrents em várias fontes, priorizando **PT-BR** (legendado, dublado e dual áudio) e ordenando por seeders.
- **Downloads P2P nativos** (librqbit): fila, velocidade, tempo restante, retomada automática ao abrir o app e som quando termina.
- Varre suas pastas, mostra os episódios que faltam e pode baixar os novos sozinho.

#### 🎥 Filmes e Séries
- Lançamentos, em alta e top IMDb (filmes e séries) com nota IMDb e Metascore.
- Classificação de qualidade: 4K, 1080p, HEVC, CAM/HDTS, dublado e dual áudio.
- **Legenda PT-BR automática** (OpenSubtitles) e controle de episódios por temporada.

#### 📖 Mangás, manhwas e manhuas
- Top do dia, da semana e do mês, lançamentos, últimos capítulos, manhwa, manhua e mangá japonês, com filtros de gênero e status.
- Várias fontes em ordem de prioridade (**MangaGeko → MangaVyvy → ManhuaPlus → ManhuaUS**) e busca por nomes alternativos.
- Leitura vertical (webtoon), da esquerda para a direita e da direita para a esquerda, com zoom.
- Baixe capítulos (um, um intervalo ou a obra toda) em **`.cbz`** e leia offline.

#### 🈯 Tradutor de balões
- O **Google Lens** lê japonês (inclusive vertical), coreano, chinês e inglês, também em páginas longas de webtoon.
- O português entra **no lugar do balão**: o texto original é apagado na cor do balão, a fonte se ajusta para **sempre caber** e narração em cima do desenho vira uma placa legível.
- As próximas páginas já vão sendo traduzidas enquanto você lê.
- Tradução gratuita embutida ou a sua chave do **Gemini, OpenAI, DeepL ou LibreTranslate**. Também há um OCR local (ocrs) como alternativa.

#### 📚 Listas, progresso e backup
- Favoritos, status (assistindo/lendo, completo, planejo, pausado, larguei), nota de 1 a 10, anotações e listas suas.
- **Importa backup do Mihon/Tachiyomi (`.tachibk`)** com favoritos, categorias e capítulos lidos.
- Backup e sincronização na nuvem: pela pasta do Google Drive, OneDrive, Dropbox ou TeraBox no PC, ou direto por Google Drive, OneDrive, Dropbox, WebDAV, pCloud e Yandex Disk.
- Servidor de sincronização na rede local para um app de celular ([protocolo](docs/MOBILE_KOTLIN_SYNC_API.md)).

#### 🎨 Do seu jeito
- Tema escuro ou claro, cores por seção, papel de parede por aba, efeito de vidro e capas animadas.
- Pastas de download por tipo, som de conclusão (pode ser um arquivo seu) e interface em **PT-BR ou EN**.
- Fica na **bandeja**, perto do relógio (pausar e retomar downloads), e pode iniciar com o Windows.
- Excluir sempre pede confirmação e manda para a **Lixeira**.
- Botão **Relatar bug / Sugerir melhoria**: abre a Issue já preenchida, sem seu nome nem seus caminhos.

### 🧠 Como funciona por dentro

- **Interface:** React 19 + TypeScript + Tailwind, dentro do [Tauri v2](https://v2.tauri.app/) (WebView2).
- **Backend:** Rust (edition 2024) — catálogos, fontes, downloads, streaming, tradutor e backup.
- **Player:** o `libmpv-2.dll` é carregado na hora e desenha numa janela nativa embaixo da interface; os controles ficam por cima, em recortes dessa janela.
- **Streaming:** o [librqbit](https://github.com/ikatson/rqbit) baixa só as partes à frente de onde você está, e um servidor HTTP local entrega o vídeo ao player (RAM quando cabe; arquivo temporário quando não cabe).
- **Tradutor:** o Google Lens lê as linhas → o Yozora agrupa em balões → confere o fundo → apaga o original → traduz com o contexto da página → escolhe a maior fonte que cabe.
- **Dados:** JSON + GZIP no seu PC e capas em cache no disco; nenhum banco de dados externo.

```text
yozora-studio/
├── src/                # Interface React (Anime, Cinema, Mangá, Listas, Downloads, Player, Configurações)
├── src-tauri/src/      # Backend Rust (fontes, torrent, tradutor, nuvem, atualização)
│   ├── player/         # libmpv embutido, menu do botão direito, Anime4K, progresso
│   └── stream/         # streaming sem disco e pacotes de episódios
├── docs/               # fotos e protocolo de sincronização com o celular
└── .github/            # CI e modelos de Issue
```

<details>
<summary><b>☁️ Como configurar o backup na nuvem</b></summary>

Abra **⚙️ Configurações → Nuvem e backups**.

**Jeito mais fácil (sem chave nenhuma):** se você usa o Google Drive para computador, OneDrive, Dropbox ou TeraBox no PC, o Yozora encontra a pasta sincronizada (ou você escolhe em **Pasta sincronizada**) e grava o `yozora-backup.json.gz` lá, conferindo antes o espaço livre.

| Serviço | Grátis | Como conecta | O que precisa |
|---|---|---|---|
| Pasta sincronizada | depende do app | pasta local | escolher a pasta do Drive/OneDrive/Dropbox/TeraBox |
| Google Drive | 15 GB | OAuth (navegador) | Client ID + Client Secret do Google Cloud |
| OneDrive | 5 GB | OAuth ou pasta | registro no Azure (`Files.ReadWrite.AppFolder`) ou a pasta do PC |
| Dropbox | 2 GB | OAuth (navegador) | App Key + App Secret |
| WebDAV (Koofr, InfiniCLOUD, Nextcloud) | 10–20 GB | usuário e senha | endereço WebDAV + senha de app |
| pCloud | 10 GB | token | token de acesso (EUA ou UE) |
| Yandex Disk | 5 GB | token | token OAuth |
| TeraBox | 1 TB | pasta | pasta do TeraBox no PC |

**Google Drive passo a passo (evita o erro 403 `access_denied`):**
1. No [Google Cloud Console](https://console.cloud.google.com/), crie um projeto (ex.: `Yozora Sync`).
2. Em **APIs e serviços → Biblioteca**, ative a **Google Drive API**.
3. Em **Tela de consentimento OAuth**: escolha **Externo**, preencha nome e e-mail, adicione o escopo `https://www.googleapis.com/auth/drive.appdata` e, em **Usuários de teste**, adicione o seu próprio Gmail.
4. Em **Credenciais → Criar credenciais → ID do cliente OAuth**, escolha **App para computador** e copie o **Client ID** e o **Client Secret**.
5. Cole os dois no Yozora (**Nuvem e backups → Google Drive**) e clique em **Entrar com Google**.

</details>

<details>
<summary><b>🛠️ Compilar a partir do código</b></summary>

Precisa de Windows 10/11, [Node.js](https://nodejs.org/) 20+ e [Rust stable](https://rustup.rs/).

```powershell
git clone https://github.com/XAlefeX/yozora-studio.git
cd yozora-studio
npm install
npm run tauri dev                    # modo desenvolvimento
npm run tauri build -- --no-bundle   # gera o .exe em src-tauri\target\release
```

- **Player:** baixe o `libmpv-2.dll` (build LGPL do [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)) e coloque em `src-tauri\lib\` (desenvolvimento) ou ao lado do `.exe`. Sem ele o app abre normalmente e só o player avisa.
- **Toolchain GNU (MinGW) com espaço no caminho da pasta:** antes de compilar, rode `$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\yozora-target"`.
- Testes: `cargo test --manifest-path src-tauri/Cargo.toml --lib` · lint: `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`.

</details>

### ⚖️ Uso responsável

O Yozora **não hospeda nenhum vídeo, mangá ou arquivo**. Ele consulta bancos de dados públicos (AniList, MyAnimeList, Kitsu, IMDb/Cinemeta, MangaUpdates) e fontes de terceiros, e o player e o torrent funcionam com o que **você** escolher abrir. Use com conteúdo que você tem o direito de acessar e respeite as leis do seu país.

### Limitações (sendo honesto)
- Só Windows 10/11 por enquanto.
- Se um site de terceiros mudar, aquela fonte pode parar até a próxima atualização.
- Tradutor: títulos gigantes estilizados e efeitos sonoros podem ficar sem tradução, e o Google às vezes traduz nomes próprios. Cada página longa de webtoon leva alguns segundos (as próximas já vão sendo preparadas).

### 🤝 Ajude o projeto
- 🐛 [Relatar um bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml) · 💡 [Sugerir uma função](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml) · ⭐ deixe uma estrela se o Yozora te ajudou
- Veja [CONTRIBUTING.md](CONTRIBUTING.md) e [SECURITY.md](SECURITY.md).

### Licença
Código sob a **[Licença MIT](LICENSE)**. O pacote para Windows inclui o **libmpv** (LGPL-2.1, sem alterações — origem e texto em [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) e [licenses/LGPL-2.1.txt](licenses/LGPL-2.1.txt)) e os shaders **[Anime4K](https://github.com/bloc97/Anime4K)** (MIT).

---

## 🇺🇸 English

> **New in 2.1:** built-in player, stream without downloading, episode packs in order, "Continue watching" to the exact second, Google Lens manga translator and automatic updates. **2.1.1:** dubbed/dual-audio movie and series torrents always first, and many more dubbed releases found. [See the full changelog](CHANGELOG.md) (in Portuguese).

### What is Yozora?

Yozora puts into one Windows app what usually takes five programs and twenty browser tabs: following the anime season, finding movies and series, reading manga, manhwa and manhua with translation, watching, downloading and keeping track of everything.

It is **free and open source (MIT)**, runs on your PC, **no mandatory account and no telemetry**. The interface is available in **English and Brazilian Portuguese**.

### ⬇️ Download & install

1. Open the **[latest release](https://github.com/XAlefeX/yozora-studio/releases/latest)** and download the full package **`Yozora-Anime-v…-win-x64.zip`** (the number is the version).
2. Extract it to a folder you own, e.g. `C:\Yozora` or `Documents\Yozora` (avoid *Program Files*: the updater writes into the app folder).
3. Run **`Yozora Anime.exe`**. Keep `libmpv-2.dll` and `WebView2Loader.dll` next to it (the player uses `libmpv-2.dll`).
4. If **"Windows protected your PC"** (SmartScreen) shows up, click **More info → Run anyway**. The executable has no paid certificate; the source is all here and SHA-256 hashes are in the release's `SHA256SUMS.txt`.

Requirements: Windows 10/11 x64, WebView2 (built into Windows 11) and a DirectX 11 GPU. Your data lives in `%APPDATA%\io.yozora.anime`. The app tells you when a new version is out, shows what changed and downloads only the files that changed.

### ✨ Features

- **🎬 Built-in player (mpv):** watch inside Yozora with styled ASS subtitles, HEVC 10-bit and GPU decoding. Right-click the video for subtitles (size, delay), audio delay, **Anime4K** (12 A/B/C modes), colors, deband, deinterlace, speed, aspect ratio and fullscreen. Audio and subtitles default to Portuguese, then English. Skip intro (file chapters or AniSkip), auto next episode, and a seek bar that never flickers.
- **📡 Stream without downloading:** plays torrents in seconds, keeping the episode **in RAM only** when it fits and fetching just a few minutes ahead. **Complete packs** (a whole season or a 200+ episode series) are listed **in order** — season, then episode, natural order when there is no number, openings/endings/OVAs last — with "Start from 1", "Continue" and next episode inside the same pack. "Keep in library" moves the episode to the anime folder when the player closes.
- **⏯️ Continue watching:** resumes at the exact second, even after closing the app — anime in Explore, movies and series in Cinema.
- **🌸 Anime:** current season, trending, aired today, upcoming, top rated, classics and any season/year (AniList, MyAnimeList, Kitsu) with genre filters; weekly schedule; multi-source torrent search with Brazilian Portuguese priority; native P2P downloads (librqbit) with queue, speed, ETA, auto-resume and a completion sound; folder scanning with missing-episode detection.
- **🎥 Movies & TV:** new releases, trending and IMDb top lists with IMDb rating and Metascore; quality detection (4K/1080p/HEVC, CAM, dubbed/dual audio); automatic Brazilian Portuguese subtitles (OpenSubtitles); per-season episode tracking.
- **📖 Manga, manhwa & manhua:** daily/weekly/monthly tops, new releases and latest chapters; sources in priority order (**MangaGeko → MangaVyvy → ManhuaPlus → ManhuaUS**) with alternate-title search; vertical (webtoon), LTR and RTL reading; offline `.cbz` downloads.
- **🈯 Speech-bubble translator:** **Google Lens** reads Japanese (including vertical), Korean, Chinese and English, even on long webtoon pages. The translation replaces the bubble: the original text is erased in the bubble's color, the font always fits, and narration over artwork becomes a readable plate. Built-in free translation, or your own **Gemini, OpenAI, DeepL or LibreTranslate** key; a local OCR (ocrs) is also available.
- **📚 Lists & backup:** favorites, statuses, 1–10 ratings, notes and custom lists; **Mihon/Tachiyomi `.tachibk` import**; cloud backup through your synced Google Drive/OneDrive/Dropbox/TeraBox folder or directly via Google Drive, OneDrive, Dropbox, WebDAV, pCloud and Yandex Disk; LAN sync server for a phone app ([protocol](docs/MOBILE_KOTLIN_SYNC_API.md)).
- **🎨 Your way:** dark/light theme, per-section colors, per-tab wallpapers, glass effect and animated covers; tray icon (pause/resume downloads) and start with Windows; deletions always ask first and go to the **Recycle Bin**; a **Report bug / Suggest feature** button opens a pre-filled issue without your name or paths.

### 🧠 How it works

React 19 + TypeScript UI inside **Tauri v2**, with a **Rust** backend. The player loads `libmpv-2.dll` at runtime and renders in a native window under the UI, with the controls on top. Streaming uses **librqbit** to fetch only the pieces ahead of your position and a local HTTP server feeds the player (RAM when it fits, a temporary file otherwise). The translator groups Google Lens lines into bubbles, checks the background, erases the original, translates with page context and picks the largest font that fits. Everything is stored locally as JSON + GZIP. See the folder map in the Portuguese section above.

<details>
<summary><b>🛠️ Build from source</b></summary>

Requires Windows 10/11, [Node.js](https://nodejs.org/) 20+ and [Rust stable](https://rustup.rs/).

```powershell
git clone https://github.com/XAlefeX/yozora-studio.git
cd yozora-studio
npm install
npm run tauri dev                    # development
npm run tauri build -- --no-bundle   # builds the .exe in src-tauri\target\release
```

- **Player:** get `libmpv-2.dll` (LGPL build from [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild)) and put it in `src-tauri\lib\` (development) or next to the `.exe`. Without it the app still runs; only the player shows a notice.
- **GNU (MinGW) toolchain with a space in the folder path:** set `$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\yozora-target"` before building.
- Tests: `cargo test --manifest-path src-tauri/Cargo.toml --lib` · lint: `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`.

</details>

### ⚖️ Responsible use

Yozora **does not host any video, manga or file**. It queries public databases (AniList, MyAnimeList, Kitsu, IMDb/Cinemeta, MangaUpdates) and third-party sources, and the player and torrent client work with whatever **you** choose to open. Only use content you have the right to access and follow the laws of your country.

### Limitations
- Windows 10/11 only for now.
- If a third-party site changes, that source may stop working until the next update.
- Translator: huge stylized titles and sound effects may stay untranslated, Google sometimes translates proper names, and a long webtoon page takes a few seconds (the next pages are prepared ahead).

### 🤝 Contributing & license
- 🐛 [Report a bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml) · 💡 [Request a feature](https://github.com/XAlefeX/yozora-studio/issues/new?template=feature_request.yml) · ⭐ star the repo if Yozora helps you
- See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).
- Code under the **[MIT License](LICENSE)**. The Windows package ships **libmpv** (LGPL-2.1, unmodified — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [licenses/LGPL-2.1.txt](licenses/LGPL-2.1.txt)) and the **[Anime4K](https://github.com/bloc97/Anime4K)** shaders (MIT).
