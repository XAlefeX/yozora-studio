# Changelog

Formato: cada versão tem as seções `### Novidades`, `### Correções` e `### Melhorias`.
O aviso de atualização dentro do app mostra exatamente essas seções.

## [2.1.1] - 2026-12-16

### Correções
- Segurança: a chave do Google Lens usada pelo tradutor saiu do código-fonte e agora entra só na hora de compilar. O GitHub tinha acusado essa chave como exposta.
- Filmes e séries: versões dubladas que já vinham na busca não eram reconhecidas como dubladas e apareciam com 0 seeders (o formato do Torrentio mudou).
- Filmes e séries: três sites brasileiros mudaram de endereço e a busca neles voltava vazia; agora segue o endereço novo.

### Melhorias
- Filmes e séries: na lista de torrents, os dublados e dual áudio aparecem sempre primeiro e, dentro de cada grupo, quem tem mais seeders vem antes. Versões CAM ficam no fim do grupo.
- Filmes e séries: a busca acha muito mais versões dubladas — os provedores brasileiros são consultados à parte e pacotes com várias temporadas ("1ª até 8ª", "S01-S06", "Temporadas completas") aparecem para qualquer temporada que eles cobrem.

## [2.1.0] - 2026-12-13

### Novidades
- Player embutido: assista dentro do Yozora, sem instalar nenhum player (motor do mpv, legendas ASS, HEVC 10-bit, aceleração pela placa de vídeo).
- Assistir sem baixar: streaming direto do torrent, guardando o episódio só na RAM quando cabe (nada no disco) e baixando só alguns minutos à frente.
- "Manter na biblioteca": o episódio que você está assistindo vai para a pasta do anime quando o player fecha.
- Pular abertura (capítulos do arquivo ou AniSkip), próximo episódio automático e "Melhorar imagem (Anime4K)".
- Botão direito em cima do vídeo: legendas (tamanho e atraso), áudio (atraso), filtros de imagem (Anime4K com os 12 modos A/B/C, cores, deband, desentrelaçar), velocidade, proporção e tela cheia.
- "Continuar assistindo": animes na aba Explorar e filmes/séries no Cinema (cada um na sua aba), voltando no segundo exato em que você parou — mesmo se fechar o app.
- Legenda PT-BR automática ao assistir filmes e séries.
- Tradutor de mangá com Google Lens: lê japonês (inclusive vertical), coreano, chinês e inglês, também em páginas longas de webtoon. O OCR local continua como alternativa (aba Tradução).
- Atualização automática pelo GitHub, com o que mudou e botões Sim/Não.
- Botão "Relatar bug / Sugerir melhoria" que abre a Issue já preenchida (sem dados pessoais).
- O app continua na bandeja (perto do relógio) ao fechar a janela, com opção de iniciar com o Windows.
- Pacotes de episódios (temporada inteira, série completa): ao assistir, aparece a lista de episódios em ordem — do 1 ao último, por temporada, com aberturas e OVAs no fim —, com "Continuar" e próximo episódio dentro do mesmo pacote (também pela aba Downloads e pelo botão direito → Episódios).

### Correções
- O som de download concluído tocava para todos os downloads antigos: agora toca uma vez só por download realmente concluído.
- Os downloads da sessão anterior não retomavam sozinhos ao abrir o app.
- Avançar o vídeo não faz mais a tela piscar: a bolinha da barra vai para onde você soltou e fica lá até o vídeo chegar.
- Tradutor de mangá: o inglês não aparece mais por trás do português, o texto traduzido sempre cabe no balão, narração e legendas em cima do desenho viram uma placa legível (antes sumiam) e nomes próprios voltam com maiúscula.

### Melhorias
- Aba Downloads com os mais recentes no topo, filtros e "Limpar concluídos".
- Botões de excluir (sempre pela Lixeira do Windows, com confirmação) em downloads, mangás offline, pastas de anime e séries acompanhadas.
- Detalhes do anime abrem na hora; torrents, nota MAL e sinopse chegam logo depois.
- Varredura de pastas muito mais rápida (uma passada, cache e processamento em paralelo).
- Novas abas de configuração: Player & Streaming, Tradução e Sistema & Atualizações.
- Leitor de mangá traduz as próximas 2 páginas em segundo plano.
- Player com áudio e legenda em português primeiro, depois inglês, e o visual do mpv (legenda clara, cores mais vivas, volume até 120%).
