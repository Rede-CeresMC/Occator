#!/usr/bin/env python3
"""Finds the plugins people made on GitHub and writes site/plugins.json, which build.py turns into pages.

Usage: GITHUB_TOKEN=... python3 site/plugins.py [owner/repo ...]

Every public repository with the topic `occator-plugin` is read. What it must have is in SAY and, for
people, in site/src/<lang>/publish.html. Nothing of a plugin is run here: its text is cleaned, its download
is opened and looked at, and a repository that misses something is listed with what it misses.
With names given, only those are looked at (an author can check a repository before publishing it).
Standard library only.
"""

import base64
import hashlib
import io
import json
import os
import re
import struct
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from html import escape
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parent
LIVE = "https://rede-ceresmc.github.io/Occator/plugins.json"
TOPIC = "occator-plugin"
OFFICIAL = "Rede-CeresMC"
CATEGORIES = ["minigame", "pvp", "economy", "admin", "chat", "worlds", "cosmetics", "utility", "library"]
ZIP_MAX, WASM_MAX, ICON_MAX = 16 << 20, 32 << 20, 256 << 10

# what is missing, in each language
SAY = {
    "fork": ("it is a fork; publish from the original repository", "é um fork; publique a partir do repositório original"),
    "archived": ("it is archived", "está arquivado"),
    "yml": ("no plugin.yml in the first folder", "falta o plugin.yml na pasta principal"),
    "name": ("plugin.yml: name must have 2 to 32 letters, numbers, _ or -", "plugin.yml: name precisa ter de 2 a 32 letras, números, _ ou -"),
    "taken": ("plugin.yml: another plugin already has this name", "plugin.yml: outro plugin já usa este name"),
    "version": ("plugin.yml: version must be like 1.0.0", "plugin.yml: version precisa ser como 1.0.0"),
    "description": ("plugin.yml: description must have 10 to 160 characters", "plugin.yml: description precisa ter de 10 a 160 caracteres"),
    "author": ("plugin.yml: no author", "plugin.yml: falta author"),
    "category": ("plugin.yml: category must be one of " + ", ".join(CATEGORIES), "plugin.yml: category precisa ser um destes: " + ", ".join(CATEGORIES)),
    "readme": ("README.md is missing or has less than 200 characters", "falta o README.md, ou ele tem menos de 200 caracteres"),
    "license": ("no license that GitHub recognises (LICENSE file)", "falta uma licença que o GitHub reconheça (arquivo LICENSE)"),
}
# about the download: the plugin is listed, without the button
NOTE = {
    "no_release": ("no release: the page has no download button", "sem release: a página fica sem o botão de baixar"),
    "tag": ("the tag of the last release is not the version of plugin.yml", "a tag do último release não é a version do plugin.yml"),
    "zip": ("the last release has no {name}.zip", "o último release não tem {name}.zip"),
    "big": ("{name}.zip is bigger than 16 MB", "{name}.zip passa de 16 MB"),
    "inside": ("{name}.zip must have {name}/plugin.yml and {name}/plugin.wasm, with the same name and version", "{name}.zip precisa ter {name}/plugin.yml e {name}/plugin.wasm, com o mesmo name e version"),
    "icon": ("icon.png must be a square PNG of 64 to 512 pixels, up to 256 KB", "icon.png precisa ser um PNG quadrado de 64 a 512 pixels, de até 256 KB"),
}


def get(url: str, accept: str = "application/vnd.github+json", limit: int = 4 << 20) -> bytes:
    """One request; None when it does not exist. The token only goes to api.github.com."""
    headers = {"Accept": accept, "User-Agent": "occator-site", "X-GitHub-Api-Version": "2022-11-28"}
    token = os.environ.get("GITHUB_TOKEN")
    if token and urllib.parse.urlsplit(url).hostname == "api.github.com":
        headers["Authorization"] = f"Bearer {token}"
    for turn in range(3):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30) as r:
                data = r.read(limit + 1)
                if len(data) > limit:
                    raise ValueError(f"{url}: more than {limit} bytes")
                return data
        except urllib.error.HTTPError as e:
            if e.code in (404, 409, 451):
                return None
            if turn == 2 or e.code not in (403, 429, 500, 502, 503):
                raise
            time.sleep(min(60, int(e.headers.get("Retry-After") or 10 * (turn + 1))))
        except (urllib.error.URLError, TimeoutError):
            if turn == 2:
                raise
            time.sleep(5)


def api(path: str):
    data = get("https://api.github.com" + path)
    return None if data is None else json.loads(data)


def file(repo: str, branch: str, path: str, limit: int = 1 << 20):
    return get(f"https://raw.githubusercontent.com/{repo}/{urllib.parse.quote(branch)}/{path}", "*/*", limit)


def yml(text: str) -> dict[str, str]:
    """plugin.yml as the server reads it: lines of `key: value`."""
    out = {}
    for line in text.splitlines():
        line = line.strip()
        if line and not line.startswith("#") and ":" in line:
            k, v = line.split(":", 1)
            v = re.sub(r"\s+#.*$", "", v).strip()
            out[k.strip().lower()] = v.strip("\"'")
    return out


def names(v: str) -> list[str]:
    return [x.strip().strip("\"'") for x in v.strip("[] ").split(",") if x.strip()]


class Clean(HTMLParser):
    """The README as GitHub renders it, once more through a list of what may stay. Links and pictures
    that were relative point to the repository."""

    KEEP = {"h1", "h2", "h3", "h4", "h5", "h6", "p", "br", "hr", "ul", "ol", "li", "pre", "code", "blockquote", "strong", "em", "b", "i", "del", "sub", "sup", "kbd", "table", "thead", "tbody", "tr", "th", "td", "details", "summary", "a", "img", "dl", "dt", "dd"}
    DROP = {"script", "style", "svg", "iframe", "form", "button", "template", "noscript", "object", "math"}
    VOID = {"br", "hr", "img"}

    def __init__(self, repo: str, branch: str):
        super().__init__(convert_charrefs=True)
        self.base = (f"https://raw.githubusercontent.com/{repo}/{branch}/", f"https://github.com/{repo}/blob/{branch}/")
        self.out, self.open, self.dropping = [], [], 0

    def link(self, url: str, picture: bool):
        url = (url or "").strip()
        if not url:
            return None
        if url.startswith("#"):
            return url if not picture and re.fullmatch(r"#[\w%-]{1,120}", url) else None
        whole = urllib.parse.urljoin(self.base[0 if picture else 1], url.lstrip("/") if url.startswith("/") and not url.startswith("//") else url)
        return whole if urllib.parse.urlsplit(whole).scheme == "https" else None

    def handle_starttag(self, tag, attrs):
        if tag in self.DROP:
            self.dropping += 1
        if self.dropping or tag not in self.KEEP:
            return
        a, more = dict(attrs), ""
        if tag == "a":
            url = self.link(a.get("href"), False)
            more = "" if not url else f' href="{escape(url)}"' if url.startswith("#") else f' href="{escape(url)}" rel="nofollow noopener ugc"'
        elif tag == "img":
            url = self.link(a.get("src"), True)
            if not url:
                return
            more = f' src="{escape(url)}" alt="{escape(a.get("alt") or "")}" loading="lazy" referrerpolicy="no-referrer"'
            for k in ("width", "height"):
                if re.fullmatch(r"\d{1,4}", a.get(k) or ""):
                    more += f' {k}="{a[k]}"'
        # the page already has its h1
        name = {"h1": "h2"}.get(tag, tag)
        self.out.append(f"<{name}{' class=top' if tag == 'h1' else ''}{more}>")
        if tag not in self.VOID:
            self.open.append(name)

    def handle_endtag(self, tag):
        if tag in self.DROP:
            self.dropping = max(0, self.dropping - 1)
            return
        name = {"h1": "h2"}.get(tag, tag)
        if self.dropping or name not in self.open:
            return
        while True:
            last = self.open.pop()
            self.out.append(f"</{last}>")
            if last == name:
                break

    def handle_data(self, data):
        if not self.dropping:
            self.out.append(escape(data))

    def done(self) -> str:
        self.close()
        return "".join(self.out) + "".join(f"</{t}>" for t in reversed(self.open))


def cleaned(html: bytes, repo: str, branch: str) -> str:
    clean = Clean(repo, branch)
    clean.feed(html.decode("utf-8", "replace"))
    return clean.done()


def icon(data: bytes) -> bool:
    if not data or len(data) < 24 or data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        return False
    w, h = struct.unpack(">II", data[16:24])
    return w == h and 64 <= w <= 512


def package(data: bytes, name: str, version: str) -> bool:
    """Whether the zip is a folder of plugins/ ready to use. Nothing is written to the disk."""
    try:
        z = zipfile.ZipFile(io.BytesIO(data))
        inside = {i.filename: i for i in z.infolist()}
        if any(n.startswith("/") or "\\" in n or ".." in n.split("/") or not n.startswith(name + "/") for n in inside):
            return False
        info, wasm = inside[f"{name}/plugin.yml"], inside[f"{name}/plugin.wasm"]
        if info.file_size > 65536 or wasm.file_size > WASM_MAX:
            return False
        y = yml(z.read(info).decode("utf-8", "replace"))
        with z.open(wasm) as f:
            magic = f.read(4)
        return (y.get("name"), y.get("version")) == (name, version) and magic == b"\0asm"
    except (KeyError, zipfile.BadZipFile, RuntimeError, NotImplementedError, OSError, EOFError):
        return False


def look(r: dict) -> dict:
    """A repository: the plugin in it, what it misses and what could be better."""
    repo, branch, missing, notes = r["full_name"], r["default_branch"], [], []
    y = yml((file(repo, branch, "plugin.yml", 65536) or b"").decode("utf-8", "replace"))
    name, version, about = y.get("name", ""), y.get("version", ""), y.get("description", "")
    authors = names(y.get("authors", "") or y.get("author", ""))
    readme = file(repo, branch, "README.md") or b""
    for bad, what in (
        (r.get("fork"), "fork"),
        (r.get("archived") or r.get("disabled"), "archived"),
        (not y, "yml"),
        (y and not re.fullmatch(r"[A-Za-z0-9_-]{2,32}", name), "name"),
        (y and not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", version), "version"),
        (y and not 10 <= len(about) <= 160, "description"),
        (y and not authors, "author"),
        (y and y.get("category") not in CATEGORIES, "category"),
        (len(readme) < 200, "readme"),
        ((r.get("license") or {}).get("spdx_id") in (None, "NOASSERTION"), "license"),
    ):
        if bad:
            missing.append(what)
    owner = r["owner"]
    out = {
        "repo": repo, "url": r["html_url"], "missing": missing, "notes": notes, "created": r["created_at"],
        "owner": {"login": owner["login"], "avatar": owner["avatar_url"], "url": owner["html_url"]},
    }
    if missing:
        return out
    picture = file(repo, branch, "icon.png", ICON_MAX) if (api(f"/repos/{repo}/contents/icon.png") or {}).get("size", ICON_MAX + 1) <= ICON_MAX else None
    if picture is not None and not icon(picture):
        notes.append("icon")
        picture = None
    html = get(f"https://api.github.com/repos/{repo}/readme", "application/vnd.github.html+json") or b""
    html_pt = get(f"https://api.github.com/repos/{repo}/contents/README.pt.md", "application/vnd.github.html+json") or b""
    profile = api(f"/users/{owner['login']}") or {}
    out["owner"].update(name=profile.get("name") or owner["login"], about=profile.get("bio") or "", since=(profile.get("created_at") or "")[:10])
    out.update(
        name=name, version=version, description={"en": about, "pt": y.get("description-pt") or about}, authors=authors[:8], category=y["category"],
        needs=names(y.get("depend", "")), occator=y.get("occator", ""), license=r["license"]["spdx_id"], stars=r["stargazers_count"],
        updated=r["pushed_at"][:10], issues=r["has_issues"], official=owner["login"] == OFFICIAL,
        icon="data:image/png;base64," + base64.b64encode(picture).decode() if picture else None, readme=cleaned(html, repo, branch), readme_pt=cleaned(html_pt, repo, branch), download=None, downloads=0, versions=[],
    )
    releases = [x for x in api(f"/repos/{repo}/releases?per_page=30") or [] if not x["draft"]]
    wanted = f"{name}.zip"
    for x in releases:
        for a in x["assets"]:
            if a["name"] == wanted:
                out["downloads"] += a["download_count"]
                out["versions"].append({"tag": x["tag_name"], "date": (x["published_at"] or "")[:10], "url": a["browser_download_url"], "page": x["html_url"], "pre": x["prerelease"]})
    last = next((x for x in releases if not x["prerelease"]), None)
    asset = last and next((a for a in last["assets"] if a["name"] == wanted), None)
    if not last:
        notes.append("no_release")
    elif last["tag_name"].removeprefix("v") != version:
        notes.append("tag")
    elif not asset:
        notes.append("zip")
    elif asset["size"] > ZIP_MAX:
        notes.append("big")
    else:
        data = get(asset["browser_download_url"], "*/*", ZIP_MAX)
        if data and package(data, name, version):
            out["download"] = {"url": asset["browser_download_url"], "size": asset["size"], "sha256": hashlib.sha256(data).hexdigest(), "date": last["published_at"][:10]}
        else:
            notes.append("inside")
    return out


def find() -> list[dict]:
    out = []
    for page in range(1, 11):
        got = api(f"/search/repositories?q=topic:{TOPIC}+is:public&sort=updated&per_page=100&page={page}")
        out += got["items"]
        if len(got["items"]) < 100:
            break
        time.sleep(2)
    return out


def main() -> None:
    asked = sys.argv[1:]
    try:
        found = [api(f"/repos/{r}") or sys.exit(f"{r}: not found, or not public") for r in asked] if asked else find()
        blocked = {l.split("#")[0].strip().lower() for l in (ROOT / "plugins-blocked.txt").read_text(encoding="utf-8").splitlines()} - {""}
        looked = []
        for r in found:
            if r["full_name"].lower() in blocked or r["owner"]["login"].lower() in blocked:
                continue
            try:
                looked.append(look(r))
            except Exception as e:  # one repository never takes the others down
                print(f"{r['full_name']}: {e}", file=sys.stderr)
    except Exception as e:
        if asked:
            raise
        # GitHub did not answer: what the site already shows stays
        print(f"keeping the published list: {e}", file=sys.stderr)
        old = get(LIVE, "*/*", 64 << 20)
        (ROOT / "plugins.json").write_bytes(old or b'{"plugins": [], "waiting": []}')
        return
    # whoever had the name first keeps it
    taken = set()
    for p in sorted((p for p in looked if not p["missing"]), key=lambda p: p["created"]):
        if p["name"].lower() in taken:
            p["missing"].append("taken")
        taken.add(p["name"].lower())
    for p in looked:
        lines = [SAY[m][0] for m in p["missing"]] + [NOTE[n][0].format(name=p.get("name", "")) for n in p["notes"]]
        print(f"{'-' if p['missing'] else 'ok'} {p['repo']}" + "".join(f"\n    {l}" for l in lines))
    if asked:
        sys.exit(any(p["missing"] for p in looked))
    listed = sorted((p for p in looked if not p["missing"]), key=lambda p: (-p["stars"], p["name"].lower()))
    waiting = [{k: p[k] for k in ("repo", "url", "missing")} for p in looked if p["missing"]]
    (ROOT / "plugins.json").write_text(json.dumps({"made": time.strftime("%Y-%m-%dT%H:%MZ", time.gmtime()), "plugins": listed, "waiting": waiting}, ensure_ascii=False), encoding="utf-8")
    print(f"{len(listed)} plugins, {len(waiting)} waiting")


if __name__ == "__main__":
    main()
