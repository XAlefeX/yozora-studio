# Contributing to Yozora Studio / Contribuindo com o Yozora Studio

[English](#english) · [Português (Brasil)](#português-brasil)

---

## English

Yozora Studio is currently in **active beta development**. Bug reports, UI/UX feedback, translation fixes, and pull requests are welcome.

### Reporting Bugs (No Coding Required)

1. Open the [Bug Report template](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml).
2. State your Windows version, Yozora release version, which tab/feature you used, and the steps to reproduce the issue.
3. Attach screenshots if it is a UI, Light/Dark theme, cover, or translation overlay issue.
4. **Never paste personal OAuth tokens, Client Secrets, or private backup files into public issues.**

### Local Development Setup

Prerequisites:
- Windows 10/11 (x64) with Microsoft Edge WebView2 Runtime
- Node.js 20+ and npm
- Rust stable toolchain (`rustup`)

```powershell
npm install
npm run dev          # Frontend only
npm run tauri dev    # Full desktop app with Rust backend
```

### Verification Before Opening a Pull Request

Run all three checks locally and make sure they pass with zero warnings:

```powershell
npm run build
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --lib
```

Keep pull requests focused on one bug fix or feature so they are easy to review.

---

## Português (Brasil)

O Yozora Studio está em **desenvolvimento beta ativo**. Relatos de bugs, sugestões de melhoria, correções de tradução e pull requests são muito bem-vindos.

### Como Relatar Bugs (Não precisa saber programar)

1. Abra o [formulário de relato de bug](https://github.com/XAlefeX/yozora-studio/issues/new?template=bug_report.yml).
2. Informe sua versão do Windows, a versão do Yozora baixada, em qual aba o problema ocorreu e como reproduzi-lo.
3. Se for bug visual (tema claro/escuro, capa ou balão de tradução), anexe um print da tela.
4. **Nunca cole Client Secret, tokens OAuth ou backups privados em issues públicas.**

### Ambiente de Desenvolvimento

Pré-requisitos:
- Windows 10/11 (x64) com WebView2 Runtime
- Node.js 20+ e npm
- Rust estável (`rustup`)

```powershell
npm install
npm run tauri dev
```

Antes de enviar um Pull Request, valide build, linter e testes:

```powershell
npm run build
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --lib
```
