# Agent guide — OFD Manager

Project-specific invariants and non-obvious domain rules for coding agents.
(`CLAUDE.md` imports this file via `@AGENTS.md`; edit only this file.)

## Workspace layout

```text
crates/ofd-core/        # Pure core: bytes in → model/text/RGBA/verify out. No FS/net/threads/UI.
  assets/roots/         #   Compiled-in NRCAC, China Tax & CWCA/AISINO SM2 CA certs (.rodata)
  tests/render_fixtures.rs  # 96-DPI golden-image regression (30 fixtures)
crates/ofd-pdf/         # Streaming searchable PDF export & PDF/JSON verification reports
crates/ofd-trust/       # Persistent trust store + HTTPS-allowlisted NRCAC/ChinaTax sync
crates/ofd-wasm/        # wasm-bindgen bindings for wasm32-unknown-unknown browser execution
crates/ofd-cli/         # CLI: info / text / render / convert / verify / trust
crates/ofd-quicklook/   # C-ABI static lib for macOS Quick Look (.appex)
apps/desktop/           # Tauri v2 + React + TypeScript desktop app
apps/web/               # Standalone zero-upload Vite + React + WASM viewer (GitHub Pages)
docs/33190-2016-*.pdf   # GB/T 33190-2016 authoritative spec
scripts/                # fetch-fonts.sh, build-wasm.sh, build-quicklook.sh, generate-sbom.py, install-hooks.sh
```

## Essential commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p ofdmanager-core --test render_fixtures --locked
npm --prefix apps/desktop run lint && npm --prefix apps/desktop run test && npm --prefix apps/desktop run build
scripts/build-wasm.sh && npm --prefix apps/web run lint && npm --prefix apps/web run build
python3 scripts/generate-sbom.py --check    # regenerate without --check after Cargo.lock/package-lock changes
scripts/fetch-fonts.sh                      # SIL OFL 1.1 Noto Serif/Sans SC (~40 MB, gitignored)
```

For visual inspection, render at 300+ DPI with `ofd-cli render <in.ofd> <out.png> --dpi 300 [--region x,y,w,h]`.

## Non-negotiable rules

1. **`ofd-core` stays pure.** No `std::fs`, network, threads, or UI — keep the `wasm32`-ready bytes-in/out boundary. (Compile-time `include_bytes!` for immutable national roots is allowed.)
2. **Implement to the standard, never to a single fixture.** Authoritative specs: `docs/33190-2016-gbt-cd-300.pdf`, GB/T 38540, GM/T 0010, RFC 5280. Never branch on vendor-only quirks to patch one sample.
3. **Parse OFD XML with a real XML parser (`roxmltree` / Python `xml.etree`), never regex.** Match elements by local name (`xmlns="http://www.ofdspec.org/2016"`).
4. **Embedded fonts & OFL-only bundling.** Resolution order: embedded (TTF/OTF/bare-CFF) → exact local OS family → alias + bundled SIL OFL 1.1 Noto SC → system fallbacks. Never bundle proprietary Microsoft fonts; emit a warning if an embedded font fails to parse.
5. **Keep golden regression green at 96 DPI.** Mean grayscale diff must stay `< 0.10`; never weaken thresholds.
6. **Faithful-to-outline by default.** Non-standard effects (e.g. `--stem`) stay opt-in.
7. **Supply-chain hygiene.** Zero CVEs / unmaintained crates / disallowed licenses (`deny.toml` enforced in CI). Update `sbom.cdx.json` via `scripts/generate-sbom.py` whenever lockfiles change.

## Non-obvious domain gotchas

- **Coordinates:** top-left origin, `+X` right, `+Y` down, millimetres (`px = mm / 25.4 * dpi`).
- **`TextCode` whitespace (§11.3):** strip formatting whitespace *before* unescaping `\0020`, and strip **only runs containing `\n`, `\r`, or `\t`** — real airline invoices emit literal interior spaces (`杭州 萧山`) that consume a `DeltaX` slot.
- **Text positioning & substitute fitting:** `DeltaX`/`DeltaY` (`g N V` = N copies of V) advance per displayed *glyph slot*, not source char. `CGTransform` glyph IDs are trusted **only** when `ResolvedFont::trusted_glyph_ids` is true (embedded or exact declared family). For substituted fonts (`!trusted_glyph_ids`), over-wide glyphs exceeding an explicit `DeltaX` slot (>1.08×) are horizontally condensed in place to prevent collisions (e.g. proportional Latin in 0.5 em `SimSun` slots); embedded/exact fonts are never altered.
- **DrawParam & paths:** inherit object `@DrawParam` → containing `Layer/@DrawParam` → `Relative` chain. A path with `Fill="true"`, `Stroke="true"`, and no resolvable fill color is stroke-only (invoice ⊗ mark), not black-filled.
- **Signatures & trust:** AISINO/CAAC CMS signatures follow GB/T 33190 §18.2.1 two-step hashing (`messageDigest == SM3(SM3(Signature.xml))`); support both `H(xml)` and `H(H(xml))`. Built-in roots & CWCA/AISINO SM2 sub-CAs live in `.rodata` and are immutable; synced App CAs and CRLs in `ofd-trust` must pass multi-hop cryptographic chain verification against trusted roots both on download and on reload from disk.
- **Image downscaling:** `tiny-skia::draw_pixmap` does not cleanly downscale huge images — pre-resize to the device footprint first.
- **System `.ttc` fonts:** deduplicate host font loads by underlying file path so multi-face macOS `.ttc` collections (e.g. `Songti.ttc`) are loaded once and don't exhaust the fallback font budget.
