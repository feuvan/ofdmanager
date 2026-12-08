#!/usr/bin/env python3
"""Generate and verify a deterministic CycloneDX 1.5 SBOM for OFD Manager.

Covers all three supply-chain ecosystems in this repository:
  1. Rust workspace crates and crates.io dependencies (Cargo.lock + cargo metadata)
  2. Desktop frontend npm packages (apps/desktop/package-lock.json)
  3. Bundled SIL OFL 1.1 Noto CJK SC fallback font assets (scripts/fetch-fonts.sh)

Usage:
  python3 scripts/generate-sbom.py                # Write sbom.cdx.json
  python3 scripts/generate-sbom.py --check        # Fail if sbom.cdx.json is stale
  python3 scripts/generate-sbom.py --audit        # Scan all SBOM purls against OSV.dev
  python3 scripts/generate-sbom.py -o path.json   # Write to custom output path
"""

from __future__ import annotations

import argparse
import base64
import json
import re
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import uuid
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUTPUT = REPO_ROOT / "sbom.cdx.json"
CYCLONEDX_SCHEMA = "http://cyclonedx.org/schema/bom-1.5.schema.json"
CYCLONEDX_SPEC_VERSION = "1.5"
UUID_NAMESPACE = uuid.UUID("6ba7b811-9dad-11d1-80b4-00c04fd430c8")  # NAMESPACE_URL

# Known single SPDX identifiers (compound expressions use {"expression": ...}).
COMPOUND_MARKERS = (" OR ", " AND ", " WITH ", "(", ")", "/")


def parse_cargo_lock_checksums(lock_path: Path) -> dict[tuple[str, str], str]:
    """Extract (name, version) -> sha256 checksum from Cargo.lock without tomllib."""
    checksums: dict[tuple[str, str], str] = {}
    name: str | None = None
    version: str | None = None
    checksum: str | None = None

    def flush() -> None:
        if name and version and checksum:
            checksums[(name, version)] = checksum

    for raw_line in lock_path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if line == "[[package]]":
            flush()
            name = version = checksum = None
        elif line.startswith("name = "):
            name = line.split("=", 1)[1].strip().strip('"')
        elif line.startswith("version = "):
            version = line.split("=", 1)[1].strip().strip('"')
        elif line.startswith("checksum = "):
            checksum = line.split("=", 1)[1].strip().strip('"')
    flush()
    return checksums


def format_licenses(raw: str | None) -> list[dict[str, Any]]:
    """Convert an SPDX license ID or expression into CycloneDX 1.5 format."""
    if not raw:
        return []
    cleaned = raw.strip()
    if not cleaned:
        return []
    if any(marker in cleaned for marker in COMPOUND_MARKERS):
        # Normalize legacy Cargo slash syntax (e.g. "MIT/Apache-2.0") to SPDX OR.
        normalized = re.sub(r"\s*/\s*", " OR ", cleaned)
        return [{"expression": normalized}]
    return [{"license": {"id": cleaned}}]


def sri_to_cyclonedx_hash(integrity: str | None) -> list[dict[str, str]]:
    """Decode npm Subresource Integrity (e.g. 'sha512-<base64>') to hex."""
    if not integrity or "-" not in integrity:
        return []
    alg_raw, b64_val = integrity.split("-", 1)
    alg_map = {
        "sha256": "SHA-256",
        "sha384": "SHA-384",
        "sha512": "SHA-512",
        "sha1": "SHA-1",
    }
    alg = alg_map.get(alg_raw.lower())
    if not alg:
        return []
    try:
        digest_hex = base64.b64decode(b64_val).hex()
    except Exception:
        return []
    return [{"alg": alg, "content": digest_hex}]


def cargo_purl(name: str, version: str) -> str:
    return f"pkg:cargo/{urllib.parse.quote(name, safe='')}@{urllib.parse.quote(version, safe='')}"


def npm_purl(name: str, version: str) -> str:
    if name.startswith("@") and "/" in name:
        scope, pkg = name.split("/", 1)
        encoded = f"{urllib.parse.quote(scope, safe='')}/{urllib.parse.quote(pkg, safe='')}"
    else:
        encoded = urllib.parse.quote(name, safe="")
    return f"pkg:npm/{encoded}@{urllib.parse.quote(version, safe='')}"


def collect_active_rust_packages() -> set[tuple[str, str]]:
    """Return the exact (name, version) pairs active across all targets.

    Using `cargo tree --target all` excludes unactivated weak-optional
    dependencies (`dep?/feat`) that Cargo records in `Cargo.lock` / raw
    `cargo metadata` but never compiles on any platform.
    """
    tree_raw = subprocess.check_output(
        [
            "cargo",
            "tree",
            "--workspace",
            "--target",
            "all",
            "--locked",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ],
        cwd=REPO_ROOT,
        text=True,
    )
    active: set[tuple[str, str]] = set()
    line_re = re.compile(r"^([A-Za-z0-9_-]+)\s+v([^\s]+)")
    for raw_line in tree_raw.splitlines():
        m = line_re.match(raw_line.strip())
        if m:
            active.add((m.group(1), m.group(2)))
    return active


def collect_rust_components() -> tuple[
    str, list[dict[str, Any]], dict[str, set[str]], list[str]
]:
    """Collect active Rust workspace & crates.io components + dependency graph."""
    meta_raw = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=REPO_ROOT,
        text=True,
    )
    meta = json.loads(meta_raw)
    checksums = parse_cargo_lock_checksums(REPO_ROOT / "Cargo.lock")
    active_pkgs = collect_active_rust_packages()

    workspace_members = set(meta.get("workspace_members", []))
    id_to_ref: dict[str, str] = {}
    components_by_ref: dict[str, dict[str, Any]] = {}
    workspace_refs: list[str] = []
    workspace_version = "0.0.0"

    for pkg in meta.get("packages", []):
        name = pkg["name"]
        version = pkg["version"]
        pkg_id = pkg["id"]
        is_workspace = pkg_id in workspace_members
        if not is_workspace and (name, version) not in active_pkgs:
            continue
        source = pkg.get("source") or ""

        if is_workspace:
            workspace_version = version
            bom_ref = f"workspace:cargo:{name}@{version}"
            workspace_refs.append(bom_ref)
        else:
            bom_ref = cargo_purl(name, version)

        id_to_ref[pkg_id] = bom_ref

        if bom_ref in components_by_ref:
            continue

        comp: dict[str, Any] = {
            "bom-ref": bom_ref,
            "type": "application" if name in ("ofdmanager-cli", "ofd-desktop") else "library",
            "name": name,
            "version": version,
            "scope": "required",
        }
        if not is_workspace and source.startswith("registry+"):
            comp["purl"] = bom_ref
            sha256 = checksums.get((name, version))
            if sha256:
                comp["hashes"] = [{"alg": "SHA-256", "content": sha256}]
        elif is_workspace:
            comp["group"] = "ofdmanager"

        licenses = format_licenses(pkg.get("license"))
        if licenses:
            comp["licenses"] = licenses

        description = (pkg.get("description") or "").strip()
        if description:
            comp["description"] = " ".join(description.split())

        ext_refs: list[dict[str, str]] = []
        repo = (pkg.get("repository") or "").strip()
        if repo:
            ext_refs.append({"type": "vcs", "url": repo})
        homepage = (pkg.get("homepage") or "").strip()
        if homepage and homepage != repo:
            ext_refs.append({"type": "website", "url": homepage})
        if ext_refs:
            comp["externalReferences"] = ext_refs

        components_by_ref[bom_ref] = comp

    deps: dict[str, set[str]] = {}
    for node in meta.get("resolve", {}).get("nodes", []):
        src_ref = id_to_ref.get(node["id"])
        if not src_ref:
            continue
        dep_refs = deps.setdefault(src_ref, set())
        for dep in node.get("deps", []):
            dst_ref = id_to_ref.get(dep["pkg"])
            if dst_ref and dst_ref != src_ref:
                dep_refs.add(dst_ref)

    return (
        workspace_version,
        list(components_by_ref.values()),
        deps,
        sorted(workspace_refs),
    )


def collect_npm_components_from(
    lock_path: Path, default_name: str
) -> tuple[list[dict[str, Any]], dict[str, set[str]], str | None]:
    """Collect npm components from a package-lock.json file."""
    if not lock_path.exists():
        return [], {}, None

    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    packages = lock.get("packages", {})
    root_meta = packages.get("", {})
    root_name = root_meta.get("name", default_name)
    root_version = root_meta.get("version", "0.0.0")
    root_ref = f"workspace:npm:{root_name}@{root_version}"

    components_by_ref: dict[str, dict[str, Any]] = {
        root_ref: {
            "bom-ref": root_ref,
            "type": "application",
            "group": "ofdmanager",
            "name": root_name,
            "version": root_version,
            "scope": "required",
            "licenses": [{"expression": "MIT OR Apache-2.0"}],
        }
    }

    # Map installed path -> bom-ref so we can reconstruct dependencies accurately.
    path_to_ref: dict[str, str] = {"": root_ref}
    # Track name -> canonical bom-ref for top-level fallback resolution.
    top_level_ref: dict[str, str] = {}

    for pkg_path, info in sorted(packages.items()):
        if not pkg_path or info.get("link"):
            continue
        # Extract package name from node_modules path (supports scoped & nested).
        parts = pkg_path.split("node_modules/")
        pkg_name = info.get("name") or parts[-1]
        version = info.get("version")
        if not pkg_name or not version:
            continue

        bom_ref = npm_purl(pkg_name, version)
        path_to_ref[pkg_path] = bom_ref
        if pkg_path == f"node_modules/{pkg_name}":
            top_level_ref[pkg_name] = bom_ref

        is_dev = bool(info.get("dev"))
        existing = components_by_ref.get(bom_ref)
        if existing is not None:
            # If the same version appears both as runtime and dev, keep required.
            if not is_dev:
                existing["scope"] = "required"
            continue

        comp: dict[str, Any] = {
            "bom-ref": bom_ref,
            "type": "library",
            "name": pkg_name,
            "version": version,
            "purl": bom_ref,
            "scope": "optional" if is_dev else "required",
        }
        hashes = sri_to_cyclonedx_hash(info.get("integrity"))
        if hashes:
            comp["hashes"] = hashes

        lic = info.get("license")
        if isinstance(lic, dict):
            lic = lic.get("type")
        licenses = format_licenses(lic)
        if licenses:
            comp["licenses"] = licenses

        resolved = info.get("resolved")
        if resolved:
            comp["externalReferences"] = [{"type": "distribution", "url": resolved}]

        components_by_ref[bom_ref] = comp

    def resolve_npm_dep(parent_path: str, dep_name: str) -> str | None:
        # Walk up nested node_modules directories matching Node resolution.
        cur = parent_path
        while cur:
            candidate = f"{cur}/node_modules/{dep_name}"
            if candidate in path_to_ref:
                return path_to_ref[candidate]
            idx = cur.rfind("/node_modules/")
            cur = cur[:idx] if idx != -1 else ""
        return top_level_ref.get(dep_name)

    deps: dict[str, set[str]] = {}
    for pkg_path, info in sorted(packages.items()):
        src_ref = path_to_ref.get(pkg_path)
        if not src_ref:
            continue
        dep_refs = deps.setdefault(src_ref, set())
        dep_maps = [
            info.get("dependencies", {}),
            info.get("optionalDependencies", {}),
        ]
        if pkg_path == "":
            dep_maps.append(info.get("devDependencies", {}))
        for dep_map in dep_maps:
            for dep_name in dep_map:
                dst_ref = resolve_npm_dep(pkg_path, dep_name)
                if dst_ref and dst_ref != src_ref:
                    dep_refs.add(dst_ref)

    return list(components_by_ref.values()), deps, root_ref


def collect_npm_components() -> tuple[
    list[dict[str, Any]], dict[str, set[str]], list[str]
]:
    """Collect frontend npm components across apps/desktop and apps/web."""
    targets = [
        (REPO_ROOT / "apps" / "desktop" / "package-lock.json", "ofd-manager-desktop"),
        (REPO_ROOT / "apps" / "web" / "package-lock.json", "ofd-manager-web"),
    ]
    merged_comps: dict[str, dict[str, Any]] = {}
    merged_deps: dict[str, set[str]] = {}
    root_refs: list[str] = []

    for lock_path, default_name in targets:
        comps, deps, root_ref = collect_npm_components_from(lock_path, default_name)
        if root_ref:
            root_refs.append(root_ref)
        for comp in comps:
            ref = comp["bom-ref"]
            existing = merged_comps.get(ref)
            if existing is None:
                merged_comps[ref] = comp
            elif comp.get("scope") == "required":
                existing["scope"] = "required"
        for src, dsts in deps.items():
            merged_deps.setdefault(src, set()).update(dsts)

    return list(merged_comps.values()), merged_deps, sorted(root_refs)


def collect_font_components() -> tuple[list[dict[str, Any]], list[str]]:
    """Parse pinned SIL OFL 1.1 fallback fonts from scripts/fetch-fonts.sh."""
    script_path = REPO_ROOT / "scripts" / "fetch-fonts.sh"
    if not script_path.exists():
        return [], []

    text = script_path.read_text(encoding="utf-8")
    base_match = re.search(r'^base="([^"]+)"', text, re.MULTILINE)
    base_url = (
        base_match.group(1)
        if base_match
        else "https://raw.githubusercontent.com/notofonts/noto-cjk/main"
    )

    components: list[dict[str, Any]] = []
    refs: list[str] = []
    pattern = re.compile(r'"([^"|]+)\|([^"|]+)\|([0-9a-f]{64})"')
    for name, rel_path, sha256 in pattern.findall(text):
        bom_ref = f"asset:font:{name}"
        refs.append(bom_ref)
        components.append(
            {
                "bom-ref": bom_ref,
                "type": "data" if name.endswith(".otf") else "file",
                "group": "notofonts/noto-cjk",
                "name": name,
                "version": sha256[:12],
                "scope": "optional",
                "description": "Bundled SIL OFL 1.1 Noto CJK SC fallback font asset fetched by scripts/fetch-fonts.sh",
                "hashes": [{"alg": "SHA-256", "content": sha256}],
                "licenses": [{"license": {"id": "OFL-1.1"}}],
                "externalReferences": [
                    {"type": "distribution", "url": f"{base_url}/{rel_path}"},
                    {"type": "vcs", "url": "https://github.com/notofonts/noto-cjk"},
                ],
            }
        )
    return components, sorted(refs)


def build_sbom() -> dict[str, Any]:
    """Assemble the complete deterministic CycloneDX 1.5 SBOM dictionary."""
    ws_version, rust_comps, rust_deps, rust_ws_refs = collect_rust_components()
    npm_comps, npm_deps, npm_root_refs = collect_npm_components()
    font_comps, font_refs = collect_font_components()

    root_ref = f"ofdmanager@{ws_version}"
    serial_uuid = uuid.uuid5(UUID_NAMESPACE, f"https://github.com/feuvan/ofdmanager#{ws_version}")

    all_components: dict[str, dict[str, Any]] = {}
    for comp in rust_comps + npm_comps + font_comps:
        all_components[comp["bom-ref"]] = comp

    merged_deps: dict[str, set[str]] = {
        root_ref: set(rust_ws_refs) | set(font_refs) | set(npm_root_refs)
    }

    for dep_map in (rust_deps, npm_deps):
        for src, dsts in dep_map.items():
            merged_deps.setdefault(src, set()).update(dsts)

    for comp_ref in all_components:
        merged_deps.setdefault(comp_ref, set())

    dependencies_list = [
        {"ref": ref, "dependsOn": sorted(dsts)}
        for ref, dsts in sorted(merged_deps.items())
    ]

    return {
        "$schema": CYCLONEDX_SCHEMA,
        "bomFormat": "CycloneDX",
        "specVersion": CYCLONEDX_SPEC_VERSION,
        "serialNumber": f"urn:uuid:{serial_uuid}",
        "version": 1,
        "metadata": {
            "tools": {
                "components": [
                    {
                        "type": "application",
                        "name": "ofdmanager-sbom-generator",
                        "version": "1.0.0",
                    }
                ]
            },
            "component": {
                "bom-ref": root_ref,
                "type": "application",
                "name": "ofdmanager",
                "version": ws_version,
                "licenses": [{"expression": "MIT OR Apache-2.0"}],
                "externalReferences": [
                    {"type": "vcs", "url": "https://github.com/feuvan/ofdmanager"}
                ],
            },
        },
        "components": [all_components[k] for k in sorted(all_components)],
        "dependencies": dependencies_list,
    }


def fetch_json_with_retry(
    url: str, payload: dict[str, Any] | None = None, attempts: int = 3
) -> dict[str, Any]:
    """Fetch JSON over HTTPS with basic retry for transient TLS/network blips."""
    last_err: Exception | None = None
    for attempt in range(attempts):
        try:
            if payload is not None:
                req = urllib.request.Request(
                    url,
                    data=json.dumps(payload).encode("utf-8"),
                    headers={"Content-Type": "application/json"},
                )
            else:
                req = urllib.request.Request(url)
            with urllib.request.urlopen(req, timeout=30) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except Exception as err:
            last_err = err
            if attempt + 1 < attempts:
                time.sleep(1.0 * (attempt + 1))
    assert last_err is not None
    raise last_err


def audit_sbom_osv(sbom: dict[str, Any]) -> int:
    """Query OSV.dev batch API for every crates.io and npm component in the SBOM."""
    targets: list[tuple[str, str, str]] = []
    for comp in sbom.get("components", []):
        purl = comp.get("purl", "")
        if purl.startswith("pkg:cargo/"):
            targets.append(("crates.io", comp["name"], comp["version"]))
        elif purl.startswith("pkg:npm/"):
            targets.append(("npm", comp["name"], comp["version"]))

    queries = [
        {"package": {"ecosystem": eco, "name": name}, "version": ver}
        for eco, name, ver in targets
    ]
    findings: list[tuple[str, str, str, str]] = []
    for i in range(0, len(queries), 100):
        batch = queries[i : i + 100]
        data = fetch_json_with_retry(
            "https://api.osv.dev/v1/querybatch", {"queries": batch}
        )
        for (eco, name, ver), res in zip(targets[i : i + 100], data.get("results", [])):
            for vuln in res.get("vulns", []):
                findings.append((eco, name, ver, vuln["id"]))

    security_vulns: list[str] = []
    informational: list[str] = []
    for eco, name, ver, vid in findings:
        detail = fetch_json_with_retry(f"https://api.osv.dev/v1/vulns/{vid}")
        summary = detail.get("summary", "")
        db_spec = detail.get("database_specific", {})
        info_kind = db_spec.get("informational")
        is_unmaintained = info_kind in ("unmaintained", "notice") or "is unmaintained" in summary.lower()
        line = f"[{eco}] {name}@{ver}: {vid} — {summary}"
        if is_unmaintained:
            informational.append(line)
        else:
            security_vulns.append(line)

    print(
        f"Audited {len(targets)} SBOM components via OSV.dev: "
        f"{len(security_vulns)} vulnerabilities, {len(informational)} informational notices."
    )
    for line in informational:
        print(f"  INFO: {line}")
    for line in security_vulns:
        print(f"  VULN: {line}", file=sys.stderr)
    return 1 if security_vulns else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help=f"Output SBOM path (default: {DEFAULT_OUTPUT.relative_to(REPO_ROOT)})",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify that the existing SBOM file matches freshly generated output.",
    )
    parser.add_argument(
        "--audit",
        action="store_true",
        help="Scan all SBOM components against the OSV.dev vulnerability database.",
    )
    args = parser.parse_args()

    sbom = build_sbom()
    rendered = json.dumps(sbom, indent=2, ensure_ascii=False) + "\n"

    if args.check:
        if not args.output.exists():
            print(
                f"ERROR: {args.output} does not exist. Run: python3 scripts/generate-sbom.py",
                file=sys.stderr,
            )
            return 1
        existing = args.output.read_text(encoding="utf-8")
        if existing != rendered:
            print(
                f"ERROR: {args.output} is out of date with Cargo.lock / package-lock.json / fetch-fonts.sh.\n"
                "Run: python3 scripts/generate-sbom.py",
                file=sys.stderr,
            )
            return 1
        print(f"OK: {args.output} is up to date ({len(sbom['components'])} components).")
    else:
        args.output.write_text(rendered, encoding="utf-8")
        print(f"Wrote {args.output} ({len(sbom['components'])} components).")

    if args.audit:
        return audit_sbom_osv(sbom)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
