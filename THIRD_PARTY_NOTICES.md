# Componentes de terceiros

O Yozora Anime (licença MIT) é distribuído junto com os componentes abaixo, cada um sob a própria licença.

## libmpv (`libmpv-2.dll`) — player embutido
- Projeto: mpv — https://github.com/mpv-player/mpv
- Licença: GNU LGPL v2.1 ou posterior (build **LGPL**, sem partes GPL).
- Build distribuído: [zhongfly/mpv-winbuild](https://github.com/zhongfly/mpv-winbuild), release `2026-12-12-55de5f1627`,
  arquivo `mpv-dev-lgpl-x86_64-20261212-git-55de5f1627.7z`
  (SHA-256 `2728062565f661c024bf33af574ba9cd4db8f4eefc8c64ddb75e440dc7ee8b76`), mpv `v0.42.0-275-g55de5f162`.
- Código-fonte correspondente: https://github.com/mpv-player/mpv/tree/55de5f1627 e scripts de build em https://github.com/zhongfly/mpv-winbuild.
- Texto da licença: arquivo `LGPL-2.1.txt` que acompanha o pacote (cópia de https://www.gnu.org/licenses/old-licenses/lgpl-2.1.txt).
- O Yozora carrega a DLL em tempo de execução. Você pode trocá-la por outro build do libmpv com o mesmo nome, ao lado do `Yozora Anime.exe`.

## Anime4K — shaders GLSL embutidos no executável
- https://github.com/bloc97/Anime4K — Licença MIT, (c) 2019-2021 bloc97.

## Microsoft Edge WebView2 (`WebView2Loader.dll`)
- Microsoft Edge WebView2 SDK — redistribuível conforme a licença do SDK: https://www.nuget.org/packages/Microsoft.Web.WebView2/
