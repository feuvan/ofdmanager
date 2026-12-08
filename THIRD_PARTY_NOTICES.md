# Third-Party Notices & Attributions

OFD Manager (Open Core) is dual-licensed under **MIT** ([LICENSE-MIT](LICENSE-MIT))
and **Apache-2.0** ([LICENSE-APACHE](LICENSE-APACHE)), Copyright (c) 2026 feuvan.

This repository incorporates or distributes the following third-party software,
font assets, public CA certificates, and test fixtures under their respective
licenses.

---

## 1. Software Dependencies (Rust & npm)

The complete, machine-readable inventory of all Rust crates (`Cargo.lock`) and
JavaScript/TypeScript packages (`apps/desktop/package-lock.json`,
`apps/web/package-lock.json`) — including exact versions, SPDX license
identifiers, SHA-256 / SRI hashes, and upstream URLs — is maintained in
[`sbom.cdx.json`](sbom.cdx.json) (CycloneDX 1.5) and enforced in CI via
[`deny.toml`](deny.toml).

All runtime and build dependencies use permissive or weak-copyleft OSI-approved
licenses (MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, MPL-2.0, Zlib,
0BSD, BSL-1.0, CC0-1.0, Unlicense, Unicode-3.0).

---

## 2. Bundled Fallback Fonts (SIL Open Font License 1.1)

Release installers and the GitHub Pages / WebAssembly bundle include the
following fallback fonts fetched by [`scripts/fetch-fonts.sh`](scripts/fetch-fonts.sh):

- **Noto Serif CJK SC** (`NotoSerifSC-Regular.otf`, `NotoSerifSC-Bold.otf`)
- **Noto Sans CJK SC** (`NotoSansSC-Regular.otf`, `NotoSansSC-Bold.otf`)
- Upstream: <https://github.com/notofonts/noto-cjk>
- License: **SIL Open Font License 1.1 (OFL-1.1)** — full license text is
  fetched and bundled alongside the font binaries as `OFL-1.1.txt`.

No proprietary Windows/Microsoft fonts (e.g. SimSun, SimHei, KaiTi, FangSong)
are included or redistributed in this repository or its release artifacts.

---

## 3. Public National & Tax Authority CA Certificates

[`crates/ofd-core/assets/roots/`](crates/ofd-core/assets/roots/) compiles
publicly published X.509 trust anchors and sub-CA certificates into read-only
memory for offline signature verification:

- **National Root CA of China (NRCAC)** — 7 SM2 / RSA root certificates
  published by <https://www.rootca.gov.cn/>
- **State Taxation Administration of China (STA)** — Electronic Invoice CA
  certificate bundle (`taxca.p7b`) published by <https://inv-veri.chinatax.gov.cn/>
- **CWCA / AISINO SM2 Sub-CA Certificates** — 6 subordinate SM2 CA certificates
  cryptographically chained to the built-in NRCAC SM2 root certificates.

---

## 4. Test Fixtures

The `.ofd` test fixtures in [`fixtures/`](fixtures/) are collected from public
upstream OFD projects (primarily [ofdrw/ofdrw](https://github.com/ofdrw/ofdrw)
and [DLTech21/ofd.js](https://github.com/DLTech21/ofd.js), both declared under
Apache-2.0). Exact upstream commits, SHA-256 hashes, and redistribution notes
are documented in [`fixtures/README.md`](fixtures/README.md).
