#!/usr/bin/env python3
"""Fetch and stage official built-in kernel binaries for mio-proxy release bundles."""

import argparse
import json
import os
import re
import shutil
import stat
import tarfile
import tempfile
import urllib.error
import urllib.request
import zipfile
from pathlib import Path


def github_headers() -> dict[str, str]:
    headers = {
        "User-Agent": "mio-proxy-release-builder",
        "Accept": "application/vnd.github+json",
    }
    token = (os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN") or "").strip()
    if token:
        headers["Authorization"] = f"Bearer {token}"
    return headers


def resolve_latest_release(owner_repo: str) -> tuple[str, list[dict]]:
    api_url = f"https://api.github.com/repos/{owner_repo}/releases/latest"
    req = urllib.request.Request(api_url, headers=github_headers())
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            payload = json.loads(resp.read().decode("utf-8"))
        tag = str(payload.get("tag_name") or "").strip()
        assets = payload.get("assets") or []
        if tag:
            return tag, assets
    except Exception as exc:
        print(f"Warning: GitHub API query failed for {owner_repo} ({exc}); falling back to redirect...")

    redirect_req = urllib.request.Request(
        f"https://github.com/{owner_repo}/releases/latest",
        headers={"User-Agent": "mio-proxy-release-builder"},
    )
    with urllib.request.urlopen(redirect_req, timeout=30) as resp:
        final_url = resp.geturl()
    match = re.search(r"/tag/([^/]+)/?$", final_url)
    if not match:
        raise RuntimeError(f"Could not resolve latest release tag for {owner_repo} from {final_url}")
    return match.group(1), []


def download_file(url: str, dest: Path) -> None:
    print(f"Downloading {url} -> {dest}")
    req = urllib.request.Request(url, headers=github_headers())
    with urllib.request.urlopen(req, timeout=180) as resp, open(dest, "wb") as out:
        shutil.copyfileobj(resp, out)
    if dest.stat().st_size == 0:
        raise RuntimeError(f"Downloaded empty archive from {url}")


def find_asset_by_names(assets: list[dict], names: list[str]) -> tuple[str, str] | None:
    by_name = {str(a.get("name") or ""): str(a.get("browser_download_url") or "") for a in assets}
    for name in names:
        if name in by_name and by_name[name]:
            return name, by_name[name]
    return None


def find_asset_by_suffix(assets: list[dict], suffixes: list[str]) -> tuple[str, str] | None:
    for suffix in suffixes:
        for asset in assets:
            name = str(asset.get("name") or "")
            url = str(asset.get("browser_download_url") or "")
            if name.endswith(suffix) and url:
                return name, url
    return None


def extract_archive(archive_path: Path, extract_dir: Path) -> None:
    name_lower = archive_path.name.lower()
    if name_lower.endswith(".zip"):
        with zipfile.ZipFile(archive_path, "r") as zf:
            zf.extractall(extract_dir)
    elif name_lower.endswith((".tar.gz", ".tgz")):
        with tarfile.open(archive_path, "r:gz") as tf:
            tf.extractall(extract_dir)
    else:
        raise RuntimeError(f"Unsupported archive format: {archive_path.name}")


def make_executable(path: Path) -> None:
    if os.name != "nt":
        mode = path.stat().st_mode
        path.chmod(mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def is_sidecar_file(filename: str, platform: str) -> bool:
    lower = filename.lower()
    if platform == "windows-x64":
        return lower.endswith(".dll")
    if platform == "macos-arm64":
        return lower.endswith(".dylib") or ".dylib." in lower
    return lower.endswith(".so") or ".so." in lower


def fetch_singbox(platform: str, dest: Path) -> None:
    tag, assets = resolve_latest_release("SagerNet/sing-box")
    ver = tag.lstrip("v")
    candidates_map = {
        "windows-x64": [f"sing-box-{ver}-windows-amd64.zip", f"sing-box-{ver}-windows-amd64v3.zip"],
        "macos-arm64": [f"sing-box-{ver}-darwin-arm64.tar.gz"],
        "linux-x64": [f"sing-box-{ver}-linux-amd64.tar.gz", f"sing-box-{ver}-linux-amd64v3.tar.gz"],
    }
    target_bin = "sing-box.exe" if platform == "windows-x64" else "sing-box"
    candidates = candidates_map[platform]
    matched = find_asset_by_names(assets, candidates)
    if matched:
        asset_name, download_url = matched
    else:
        asset_name = candidates[0]
        download_url = f"https://github.com/SagerNet/sing-box/releases/download/{tag}/{asset_name}"

    with tempfile.TemporaryDirectory(prefix="mio-singbox-") as tmp:
        tmp_dir = Path(tmp)
        archive_path = tmp_dir / asset_name
        extract_dir = tmp_dir / "extract"
        extract_dir.mkdir(parents=True, exist_ok=True)
        download_file(download_url, archive_path)
        extract_archive(archive_path, extract_dir)

        found_bin = next((p for p in extract_dir.rglob(target_bin) if p.is_file()), None)
        if found_bin is None:
            raise RuntimeError(f"Could not locate {target_bin} inside {asset_name}")

        dest_bin = dest / target_bin
        shutil.copy2(found_bin, dest_bin)
        make_executable(dest_bin)

        for item in found_bin.parent.iterdir():
            if item.is_file() and is_sidecar_file(item.name, platform):
                shutil.copy2(item, dest / item.name)

    print(f"Bundled sing-box {tag} ({asset_name}) -> {dest_bin} ({dest_bin.stat().st_size} bytes)")


def fetch_concord(platform: str, dest: Path, version_dest: Path) -> None:
    tag, assets = resolve_latest_release("concord-net/concord")
    ver = tag.lstrip("v")
    ver_dot = ver.replace("+", ".")
    suffix_map = {
        "windows-x64": ["-x86_64-pc-windows-msvc.zip"],
        "macos-arm64": ["-aarch64-apple-darwin.tar.gz"],
        "linux-x64": ["-x86_64-unknown-linux-gnu.tar.gz"],
    }
    target_bin = "concord.exe" if platform == "windows-x64" else "concord"
    suffixes = suffix_map[platform]
    matched = find_asset_by_suffix(assets, suffixes)
    if matched:
        asset_name, download_url = matched
    else:
        asset_name = f"concord-v{ver_dot}{suffixes[0]}"
        download_url = f"https://github.com/concord-net/concord/releases/download/{tag}/{asset_name}"

    with tempfile.TemporaryDirectory(prefix="mio-concord-") as tmp:
        tmp_dir = Path(tmp)
        archive_path = tmp_dir / asset_name
        extract_dir = tmp_dir / "extract"
        extract_dir.mkdir(parents=True, exist_ok=True)
        download_file(download_url, archive_path)
        extract_archive(archive_path, extract_dir)

        files = [
            p
            for p in extract_dir.rglob("*")
            if p.is_file()
            and not p.name.startswith(".")
            and p.suffix.lower() not in {".md", ".txt", ".sig", ".sha256"}
        ]
        found_bin = None
        if platform == "windows-x64":
            found_bin = next((p for p in files if p.name.lower() == "concord.exe"), None) or next(
                (p for p in files if p.suffix.lower() == ".exe"), None
            )
        else:
            found_bin = (
                next((p for p in files if p.name.lower() == "concord"), None)
                or next((p for p in files if p.name.lower().startswith("concord")), None)
                or (files[0] if len(files) == 1 else None)
            )
        if found_bin is None:
            raise RuntimeError(f"Could not locate {target_bin} inside {asset_name}; files={[str(p) for p in files]}")

        dest_bin = dest / target_bin
        shutil.copy2(found_bin, dest_bin)
        make_executable(dest_bin)

        for item in found_bin.parent.iterdir():
            if item.is_file() and is_sidecar_file(item.name, platform):
                shutil.copy2(item, dest / item.name)

    version_dest.mkdir(parents=True, exist_ok=True)
    version_file = version_dest / ".concord.version"
    version_file.write_text(f"{ver}\n", encoding="utf-8")
    print(
        f"Bundled concord {tag} ({asset_name}) -> {dest_bin} ({dest_bin.stat().st_size} bytes), "
        f"version marker -> {version_file}"
    )


def pack_zip(stage_dir: Path, zip_out: Path, required_files: list[str]) -> None:
    zip_out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(zip_out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for item in sorted(stage_dir.iterdir(), key=lambda p: p.name):
            if item.is_file():
                zf.write(item, arcname=item.name)
    if not zip_out.is_file() or zip_out.stat().st_size == 0:
        raise RuntimeError(f"Failed creating built-in kernel archive: {zip_out}")
    with zipfile.ZipFile(zip_out, "r") as zf:
        names = set(zf.namelist())
    for req in required_files:
        if req not in names:
            raise RuntimeError(f"Archive {zip_out} missing required entry {req}; entries={sorted(names)}")
    print(f"Packed built-in kernel archive -> {zip_out} ({zip_out.stat().st_size} bytes), entries={sorted(names)}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Download official built-in kernel for release bundles.")
    parser.add_argument("--kernel", required=True, choices=["sing-box", "concord"])
    parser.add_argument("--platform", required=True, choices=["windows-x64", "macos-arm64", "linux-x64"])
    parser.add_argument("--dest", default=None)
    parser.add_argument("--version-dest", default=None)
    parser.add_argument("--zip-out", default=None)
    args = parser.parse_args()

    if not args.dest and not args.zip_out:
        parser.error("At least one of --dest or --zip-out is required")

    target_bin = (
        ("sing-box.exe" if args.platform == "windows-x64" else "sing-box")
        if args.kernel == "sing-box"
        else ("concord.exe" if args.platform == "windows-x64" else "concord")
    )

    if args.zip_out and not args.dest:
        with tempfile.TemporaryDirectory(prefix="mio-builtin-stage-") as stage:
            stage_dir = Path(stage)
            if args.kernel == "sing-box":
                fetch_singbox(args.platform, stage_dir)
                pack_zip(stage_dir, Path(args.zip_out), [target_bin])
            else:
                fetch_concord(args.platform, stage_dir, stage_dir)
                pack_zip(stage_dir, Path(args.zip_out), [target_bin, ".concord.version"])
        return

    dest = Path(args.dest)
    dest.mkdir(parents=True, exist_ok=True)
    version_dest = Path(args.version_dest) if args.version_dest else dest

    if args.kernel == "sing-box":
        fetch_singbox(args.platform, dest)
        if args.zip_out:
            pack_zip(dest, Path(args.zip_out), [target_bin])
    else:
        fetch_concord(args.platform, dest, version_dest)
        if args.zip_out:
            if version_dest != dest and (version_dest / ".concord.version").is_file():
                shutil.copy2(version_dest / ".concord.version", dest / ".concord.version")
            pack_zip(dest, Path(args.zip_out), [target_bin, ".concord.version"])


if __name__ == "__main__":
    main()
