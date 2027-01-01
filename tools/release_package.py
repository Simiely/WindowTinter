#!/usr/bin/env python3
"""标准发版打包脚本：按 Cargo.toml 版本构建静态 Release exe，生成标准 zip 与 schema 2 latest.json。

用法：
    python tools/release_package.py --out <输出目录> [--notes "更新说明"]

产物（供 GitHub Release 上传）：
    WindowTinter-<ver>-windows-x64.zip   内含根级 WindowTinter.exe（内置在线更新与管理器通用）
    latest.json                          schema 2 清单，platforms['windows-x86_64'] 含 url/size/sha256
"""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib
import zipfile


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, help="产物输出目录")
    ap.add_argument("--repo", default="Simiely/WindowTinter", help="GitHub owner/repo")
    ap.add_argument("--notes", default="", help="更新说明（写入 latest.json notes 字段）")
    ap.add_argument("--skip-build", action="store_true", help="复用已构建的 target/release/WindowTinter.exe")
    args = ap.parse_args()

    root = Path(__file__).resolve().parent.parent
    with open(root / "Cargo.toml", "rb") as f:
        ver = tomllib.load(f)["package"]["version"]
    tag = f"v{ver}"
    asset_name = f"WindowTinter-{ver}-windows-x64.zip"
    url = f"https://github.com/{args.repo}/releases/download/{tag}/{asset_name}"

    if not args.skip_build:
        env = dict(os.environ)
        env["RUSTFLAGS"] = "-C target-feature=+crt-static"
        subprocess.run(
            ["cargo", "build", "--release", "--offline", "--bin", "WindowTinter"],
            cwd=root,
            env=env,
            check=True,
        )

    exe = root / "target" / "release" / "WindowTinter.exe"
    out_dir = Path(args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    zip_path = out_dir / asset_name
    with zipfile.ZipFile(zip_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        zf.write(exe, arcname="WindowTinter.exe")

    data = zip_path.read_bytes()
    sha256 = hashlib.sha256(data).hexdigest()
    pub_date = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    notes = args.notes.strip() or f"WindowTinter {ver} 正式版"
    manifest = {
        "schema": 2,
        "app": "windowtinter",
        "version": ver,
        "channel": "stable",
        "notes": notes,
        "pub_date": pub_date,
        "platforms": {
            "windows-x86_64": {
                "url": url,
                "size": len(data),
                "sha256": sha256,
                "mirrors": [],
            }
        },
    }
    json_path = out_dir / "latest.json"
    json_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"version: {ver} ({tag})")
    print(f"zip:     {zip_path} ({len(data)} bytes)")
    print(f"sha256:  {sha256}")
    print(f"latest:  {json_path}")


if __name__ == "__main__":
    main()
