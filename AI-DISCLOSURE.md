# AI Disclosure Log

Flathub requires submitters to disclose AI-generated code, documentation and packaging, identifying the affected parts and approximate extent. This file is that record. It is maintained as the project is built so the final disclosure is accurate.

- **AI agents** (Cursor etc.): append one row per task. Never edit or delete existing rows.
- **Human maintainer:** add a row whenever you substantially rewrite AI-generated code ("rewritten by hand"), and fill in the *Reviewed* column after you have read and understood the change.

Extent scale: **Generated** = written mostly by AI · **Assisted** = human-written with AI suggestions or fixes · **Rewritten** = AI output later rewritten by hand.

## Not AI-generated (by policy)
- Flatpak manifest (`build-aux/*.json`) and `cargo-sources.json`: written by the maintainer
- Flathub submission PR, commit messages and review replies: written by the maintainer
- UI designs in `docs/screens/`: produced with AI assistance during design exploration (see below)

## Log

| Date | Milestone | Files / area | What was done | Extent | Reviewed by human |
|---|---|---|---|---|---|
| 2026-12-07 | Design | `docs/HANDOFF.md`, `AGENTS.md`, `docs/screens/*` | Product spec, agent rules and SVG mockups drafted with Claude during design sessions | Generated (reviewed and directed by maintainer) | ☐ |
| 2026-12-07 | Setup | `README.md`, `.gitignore`, `.editorconfig` | Starter repository files drafted with Claude | Generated | ☐ |
| 2026-12-07 | Design | `docs/HANDOFF.md`, `docs/screens/make_screens.py`, `docs/screens/*.svg`, `docs/screens/dark/*.svg` | Revised the screen spec and regenerated the mockups from the design review: Trash copy and restore, hard links unavailable across disks, scan navigation, needs-review badges, similar-image grid and compare page, Smart Select fit, preferences without local AI, left-out-of-scan actions | Generated | ☐ |
| 2026-12-07 | Design | `docs/HANDOFF.md`, `docs/screens/make_screens.py`, `docs/screens/5-similar-images.svg`, `docs/screens/dark/5-similar-images.svg` | Added a pinned photo sort on the similar-images grid (best quality, largest file, most alike, newest, name). The kept photo stays first while the grid scrolls | Generated | ☐ |
| 2026-12-07 | Setup | `docs/DEVELOPMENT.md`, `scripts/check-dev-env.sh`, `README.md`, `.gitignore` | Developer setup guide, env check script, README build section, gitignore for Cargo/Meson/Flatpak outputs | Generated | ☐ |
| 2026-12-07 | Docs | `docs/SPEC.md`, `docs/ARCHITECTURE.md`, `docs/HANDOFF.md` (removed), `AGENTS.md`, `README.md`, `docs/DEVELOPMENT.md` | Renamed handoff into SPEC + ARCHITECTURE; shortened both; updated links | Generated | ☐ |

## Summary for the Flathub PR (fill in before submitting)
> Approximate share of AI-generated code: __%. Affected areas: __. Everything was reviewed and tested by the maintainer. The manifest and this submission were written by hand.
