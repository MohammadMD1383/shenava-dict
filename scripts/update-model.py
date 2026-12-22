#!/usr/bin/env python3
"""Point shenava_release.rs at the newest Shenava Rizeh .tzf model on Hugging Face."""

import json
import pathlib
import re
import urllib.request

API = "https://huggingface.co/api/models"
RELEASE = pathlib.Path(__file__).resolve().parent.parent / "crates/dictate-core/src/shenava_release.rs"


def get(url):
    with urllib.request.urlopen(url, timeout=30) as response:
        return json.load(response)


def version(text):
    return tuple(int(part) for part in text.split("."))


def main():
    source = RELEASE.read_text()
    current = re.search(r'VERSION: &str = "([\d.]+)"', source)[1]

    found = []
    for model in get(f"{API}?author=Reza2kn&search=Shenava-Rizeh&limit=200"):
        match = re.fullmatch(r"Reza2kn/Shenava-Rizeh-v(\d+\.\d+)", model["id"])
        if match and version(match[1]) > version(current):
            found.append((version(match[1]), match[1], model["id"]))

    for _, new, repo in sorted(found, reverse=True):
        info = get(f"{API}/{repo}?blobs=true")
        name = f"shenava-rizeh-v{new}.tzf"
        blob = next((f for f in info["siblings"] if f["rfilename"] == name), None)
        if not blob or "lfs" not in blob:
            continue
        sha, digest, size = info["sha"], blob["lfs"]["sha256"], blob["size"]
        if not (re.fullmatch(r"[0-9a-f]{40}", sha) and re.fullmatch(r"[0-9a-f]{64}", digest)):
            raise SystemExit(f"unexpected metadata for {repo}")
        url = f"https://huggingface.co/{repo}/resolve/{sha}/{name}"
        for key, value in (("VERSION", new), ("FILE", name), ("URL", url), ("SHA256", digest)):
            source = re.sub(rf'({key}: &str = ")[^"]*"', rf'\g<1>{value}"', source)
        source = re.sub(r"(SIZE_BYTES: u64 = )\d+", rf"\g<1>{int(size)}", source)
        RELEASE.write_text(source)
        print(new)
        return


if __name__ == "__main__":
    main()
