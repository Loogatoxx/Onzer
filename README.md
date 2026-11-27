# 🎧 Onzer

**A 100 % local, offline music player that you fully control.**
Your music, on your disk, with a recommendation engine that learns from you. No cloud, no account, no telemetry.

![Rust](https://img.shields.io/badge/Rust-backend-000000?style=flat-square&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat-square&logo=tauri&logoColor=white)
![React](https://img.shields.io/badge/React-19-61DAFB?style=flat-square&logo=react&logoColor=black)
![SQLite](https://img.shields.io/badge/SQLite-WAL%20%2B%20FTS5-003B57?style=flat-square&logo=sqlite&logoColor=white)
![Built with Claude Code](https://img.shields.io/badge/Built%20with-Claude%20Code-D97757?style=flat-square)

🇫🇷 [Version française](README.fr.md)

<!-- DEMO -->

## The idea

Onzer works like a local Spotify. You bring your own audio files, and the app sorts them, analyses them and learns your listening habits, so it can suggest the right music at the right moment.

| Pillar | What it means |
|---|---|
| 🎵 **Offline player** | Gapless playback, crossfade, ReplayGain normalisation. No connection needed. |
| 🧠 **On-device recommendations** | Audio signal analysis, plus learning from your plays, skips and time-of-day context |
| 📊 **Rich stats** | A permanent dashboard and an "Onzer Wrapped" generated entirely on your machine |
| 🤖 **Automatic import** | A watched folder and a local API: an external script drops files, Onzer sorts and tags them |

## Tech stack

- **Shell:** [Tauri 2](https://v2.tauri.app/)
- **Backend:** Rust (audio, database, analysis, recommendation)
- **Frontend:** React 19 + TypeScript + Vite
- **UI:** Tailwind CSS v4 + shadcn/ui + Motion
- **Database:** SQLite (WAL + FTS5)

The current target is **macOS**. The architecture is deliberately *Android-ready*, see [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Getting started

Requirements: Node.js ≥ 20, Rust ≥ 1.77, Xcode Command Line Tools.

```bash
npm install
npm run app
```

| Command | Effect |
|---|---|
| `npm run app` | Runs the app in development (frontend + Rust backend) |
| `npm run app:build` | Builds a `.app` and a `.dmg` |
| `npm run build` | Type-checks and builds the frontend only |
| `cargo test` *(in `src-tauri/`)* | Runs the core test suite |

> **Note:** the Rust build cache quickly grows past 3 GB. On my machine it lives in an APFS disk image on an external SSD, because exFAT volumes break Tauri's build script with AppleDouble `._*` files. See ADR-009 in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

## Documentation

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): architecture decision records (ADRs)
- [`docs/DB_SCHEMA.md`](docs/DB_SCHEMA.md): database schema
- [`docs/IMPORT_API.md`](docs/IMPORT_API.md): local import API

## How it was built

Onzer is my largest project. I built it with **Claude Code**, and each architecture choice is recorded as an ADR. The complete development log (more than 1,300 lines of prompts, answers and decisions) is in [`historique_prompts.md`](historique_prompts.md) (in French).

## License

Personal project. Onzer does not download, distribute or host any content. It only plays files the user already has on their machine.
