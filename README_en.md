# OFD Manager

A cross-platform viewer, verifier, and converter for **OFD** files — *Open
Fixed-layout Document* (GB/T 33190-2016), China's national fixed-layout document
standard used for VAT e-invoices, airline e-tickets, certificates, and official
government documents.

[中文](README.md) · [**Live WebAssembly Demo (Zero-Upload, Offline)**](https://feuvan.github.io/ofdmanager/)

The core architecture implements faithful OFD **parsing, rendering, cryptographic
verification, and PDF conversion** once in portable Rust, powering a full-featured
CLI, a cross-platform Tauri v2 desktop app (macOS / Windows / Linux), a **pure
client-side WebAssembly web viewer**, and native macOS Quick Look extensions.

> Status: **v0.5.1 — production-ready for daily use.** Validated against real-world
> VAT e-invoices, airline itineraries, certificates, multi-version official
> documents, 30 golden-image regression renders, and real SM2/RSA signatures.

## Components

- **`crates/ofd-core`**: Pure Rust core (bytes in → document model / text / RGBA
  bitmap / verification report out). No filesystem, network, threads, or UI; embeds
  read-only national root CAs in `.rodata` while keeping a `wasm32`-ready boundary.
- **`crates/ofd-pdf`**: Streaming searchable PDF exporter (invisible selectable CJK
  text layer) and vector PDF / JSON verification report generator.
- **`crates/ofd-trust`**: Tamper-resistant persistent trust store and official
  HTTPS sync engine for NRCAC roots, operating CAs, and CRLs.
- **`crates/ofd-cli`**: Command-line toolkit (`info`, `text`, `render`, `convert`,
  `verify`, `trust sync/list`).
- **`crates/ofd-wasm`**: `wasm-bindgen` bindings compiling `ofd-core` + `ofd-pdf`
  for `wasm32-unknown-unknown` in-browser execution.
- **`crates/ofd-quicklook`**: C-ABI static library backing the macOS Quick Look
  extensions.
- **`apps/desktop`**: Cross-platform Tauri v2 + React + TypeScript desktop app.
- **`apps/web`**: Standalone zero-upload Vite + React + WebAssembly browser viewer
  & verifier (deployed to [GitHub Pages](https://feuvan.github.io/ofdmanager/) and
  packaged as a portable static bundle on GitHub Releases).

## macOS preview

![OFD Manager macOS app home screen](docs/macos-home.png)

## What works

- **Full GB/T 33190-2016 parsing & rendering**:
  - Text (vertical layout, per-glyph `DeltaX`/`DeltaY`, `CGTransform` ligatures),
    vector paths (arcs & cubics), axial/radial gradients, tiling patterns,
    `CompositeObject`, path & text clips, layer/object alpha, `ImageMask`/borders,
    `moxcms` ICC color management, TIFF / JBIG2 / JPEG / PNG / BMP images, and
    GB18030 XML decoding.
  - Multi-document (`DocBody`) & historical `Versions` switching, `Extensions` &
    `CustomTags`, attachment viewer/export, interactive `CT_Action` links (`Goto` /
    `URI` / `GotoA`), print mode (`Print="false"` filtering), and `VPreferences` /
    `Permissions` inspection.
- **High-fidelity cross-platform font engine**:
  - Powered by Google Fonts' `skrifa` + `fontdb`; always prefers embedded document
    fonts (TrueType, OpenType/CFF, and bare-CFF).
  - Resolves exact local OS fonts first and falls back deterministically to
    redistributable **SIL OFL 1.1 Noto Serif SC / Noto Sans SC**, with per-character
    coverage fallback, `.ttc` collection file deduplication, and Acrobat/PDFium-style
    horizontal `DeltaX` slot fitting for over-wide substituted glyphs.
- **4-layer signature & seal verification + built-in national trust store**:
  - **Electronic seals** (GB/T 38540 / GM/T 0031): renders raster seals, recursive
    embedded OFD vector seals, and cross-page straddle-seal (`骑缝章`) clips.
  - **4-layer verification**: protected-file digests (`SM3`/`SHA-256`/`SHA-1`/`MD5`)
    + uncovered-file audit, `Signature.xml` binding (including GB/T 33190 §18.2.1
    pre-hashed CMS `SM3(SM3(Signature.xml))`), `SM2-with-SM3` & pure-Rust
    `RSASSA-PKCS1-v1_5` cryptographic checks, and SESeal maker + `certList` +
    visual seal spoofing verification.
  - **Tamper-resistant built-in CAs + official sync + CRL revocation**: compiles
    7 official NRCAC national root CAs (SM2/RSA), the China Tax CA bundle
    (`taxca.p7b`), and 6 NRCAC-chained CWCA/AISINO SM2 sub-CAs into read-only
    `.rodata` (immune to local FS-hook substitution). Auto-syncs (24h) and manually
    syncs Roots / Operating CAs (`yyCAzs`) / CRLs (`zszxlb`) over allowlisted HTTPS
    with multi-hop root-chain cryptographic verification both on download and reload.
- **PDF export, search & desktop workflow**:
  - Streaming **searchable PDF** (copyable/searchable CJK text), image-only PDF &
    PNG export, batch conversion queue (page ranges, conflict policies, cancel), and
    audit-ready PDF/JSON verification reports.
  - Transparent text-selection overlay, cross-page full-text search highlighting,
    thumbnails, outline navigation, native printing, Trust Store management UI,
    drag-and-drop, and dark mode.
- **macOS Quick Look**: native Finder spacebar multi-page preview and thumbnails
  bundled inside the desktop app (macOS 12+).
- **Supply-chain security**: CI enforces `cargo-deny` (zero known CVEs, zero
  unmaintained crates) and deterministic CycloneDX 1.5 SBOM (`sbom.cdx.json`)
  verification; every release ships `SHA256SUMS.txt` and a CycloneDX SBOM.

Remaining minor gaps: CCITT/G4 compressed images, `GouraudShd`/`LaGouraudShd` mesh
shadings, and a few rare non-standard blend modes.

## Quick start

Requirements: a recent Rust toolchain (plus Node.js 20+ for the desktop frontend).

```bash
# Inspect metadata, font resolution, versions, attachments, and warnings
cargo run -p ofd-cli -- info invoice.ofd [--json]

# Extract reading-order text (optionally with mm bounding boxes)
cargo run -p ofd-cli -- text invoice.ofd [--page 0] [--json]

# Render a page to 300-DPI PNG (supports region crop and print mode)
cargo run -p ofd-cli -- render invoice.ofd out.png --dpi 300 [--page 0] [--region 0,0,800,400] [--for-print]

# Convert to a searchable (or image-only) PDF
cargo run -p ofd-cli -- convert invoice.ofd out.pdf --dpi 300 [--pages 1-3] [--image-only]

# Sync official NRCAC/ChinaTax roots, operating CAs, and CRLs
cargo run -p ofd-cli -- trust sync [--roots] [--app-cas] [--crls]
cargo run -p ofd-cli -- trust list

# Verify digests, SM2/RSA signatures, CA trust chain, and CRL revocation
cargo run -p ofd-cli -- verify invoice.ofd [--ca custom.p7b] [--crl extra.crl] [--report audit.pdf] [--json]
```

Fetch the redistributable **SIL OFL 1.1** deterministic CJK fallback fonts
(Noto Serif SC / Noto Sans SC, ~40 MB, gitignored):

```bash
scripts/fetch-fonts.sh
```

## Quick Look on macOS

The desktop app bundles two macOS Quick Look extensions (`.appex`):

- **Preview** (`OFDQuickLookPreview`): select an `.ofd` file in Finder and press
  Space for a native multi-page preview (first 32 pages at 144 DPI by default).
- **Thumbnail** (`OFDQuickLookThumbnail`): first-page thumbnails in Finder icon
  view and the Quick Look list.

| Item | Notes |
| --- | --- |
| System requirement | Extensions need macOS 12+; the app itself is unchanged |
| Supported UTIs | `public.ofd` (declared by macOS 27.2+) and `com.ofdmanager.ofd` (exported by the app; fallback on older macOS) |
| Install | Put `OFD Manager.app` in `/Applications` (or another LaunchServices-indexed location) and launch it once so the extensions get registered |
| Verify | Select an `.ofd` in Finder and press Space; or use `qlmanage -p invoice.ofd` / `qlmanage -x -t -s 512 -o out invoice.ofd` |

macOS 27.2+ ships its own OFD Quick Look extension (`com.apple.OFDPreview`). When
both are enabled, configure priority in **System Settings > General > Login Items
& Extensions**, or via `pluginkit`:

```bash
# Prefer the OFD Manager preview extension; restore system default with
# pluginkit -e default -i com.apple.OFDPreview
pluginkit -e use -i com.ofdmanager.desktop.quicklook.preview
pluginkit -e ignore -i com.apple.OFDPreview
```

See [`docs/quicklook.md`](docs/quicklook.md) for architecture, build, and
verification steps.

## Project layout

```text
crates/
  ofd-core/       Pure Rust core (parse → model → text → bitmap → verify) + built-in roots.
  ofd-pdf/        Streaming searchable PDF exporter & PDF/JSON verification reports.
  ofd-trust/      Tamper-resistant trust store & official HTTPS CA/CRL sync engine.
  ofd-cli/        Command-line front-end: info, text, render, convert, verify, trust.
  ofd-quicklook/  C-ABI static library backing the macOS Quick Look extensions.
apps/desktop/     Tauri v2 + React + TypeScript desktop app.
  macos/quicklook/  macOS Quick Look preview/thumbnail extensions (Swift + .appex).
fixtures/         Sample OFD files and 96-DPI golden reference renders.
docs/             GB/T 33190 standard and architecture documentation.
scripts/          fetch-fonts.sh, build-quicklook.sh, generate-sbom.py, install-hooks.sh.
```

## Building and testing

```bash
cargo build --workspace
cargo test --workspace --locked
```

The test suite includes **30 golden-image regression checks** to catch layout,
color, or font regressions automatically.

Desktop frontend & SBOM verification:

```bash
npm --prefix apps/desktop ci
npm --prefix apps/desktop run lint
npm --prefix apps/desktop run test
npm --prefix apps/desktop run build
python3 scripts/generate-sbom.py --check
```

macOS Quick Look self-check and full desktop bundle:

```bash
scripts/build-quicklook.sh --check
cd apps/desktop && npx tauri build --bundles app
```

## Git commit checks

Enable the shared pre-commit hook once per clone:

```bash
scripts/install-hooks.sh
```

The hook checks staged whitespace and runs CI-equivalent Rust (`fmt`, `clippy`,
`test`), frontend (`lint`, `test`, `build`), and CycloneDX SBOM freshness checks.

## Roadmap

- Continue refining the auditable GB/T 33190 rendering and 4-layer SM2/RSA verification engine
- Community desktop polish (recent files, multi-tab workspace, full certificate chain tree, bilingual i18n)
- Commercial editions (private repository): iOS / Mac App Store distribution and Pro invoice/reimbursement workflows built on top of this open-source core

## Standards

- **GB/T 33190-2016** — OFD fixed-layout document format
- **GB/T 38540-2020 / GM/T 0031** — Electronic seal (SES) specification
- **GM/T 0010 / RFC 5652** — SM2 / CMS SignedData syntax
- **GB/T 32905 / GB/T 32918** — SM3 hash and SM2 elliptic-curve signature
- **RFC 5280 / RFC 8017** — X.509 certificate chains, CRLs, and RSA PKCS#1 v1.5

## Open Core & Licensing

This repository is dual-licensed under **MIT OR Apache-2.0**, at your option.
See [`LICENSE-MIT`](LICENSE-MIT), [`LICENSE-APACHE`](LICENSE-APACHE), and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for full details.

- **Public Open Core (`MIT OR Apache-2.0`)**: `ofd-core`, `ofd-pdf`, `ofd-trust`,
  `ofd-wasm`, `ofd-quicklook`, `ofd-cli`, the community desktop app (`apps/desktop`),
  and the zero-upload WebAssembly viewer (`apps/web`). Rendering and cryptographic
  verification remain open and auditable.
- **Commercial Editions (separate private repository)**: iOS / Mac App Store
  native packaging, App Sandbox / StoreKit integration, and Pro reimbursement/archiving
  workflows built on top of this open-source core.
- **Contributions**: Unless you explicitly state otherwise, any contribution
  intentionally submitted for inclusion in this repository shall be dual-licensed
  under **MIT OR Apache-2.0**, without any additional terms or conditions.
- **Trademarks**: These licenses apply to the source code only and do not grant
  permission to use the "OFD Manager" name, app icons, or brand marks for
  competing App Store or redistributed listings.

## Fonts & fixtures

Documents that embed their fonts render directly from their embedded outlines.
For documents that only *name* a font (e.g. 宋体/SimSun), the renderer prefers
exact local OS fonts and falls back deterministically to **SIL OFL 1.1**-licensed
**Noto Serif SC / Noto Sans SC** (fetched via `scripts/fetch-fonts.sh`, zero
proprietary Windows fonts), making release bundles safe for commercial and App
Store distribution.

See [`fixtures/README.md`](fixtures/README.md) for sample OFD sources, SHA-256
checksums, and licensing notes.
