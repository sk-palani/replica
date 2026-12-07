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

## Summary for the Flathub PR (fill in before submitting)
> Approximate share of AI-generated code: __%. Affected areas: __. Everything was reviewed and tested by the maintainer. The manifest and this submission were written by hand.
