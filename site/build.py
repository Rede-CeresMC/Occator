#!/usr/bin/env python3
"""Builds the Occator documentation site (GitHub Pages).

Usage: python3 site/build.py [output folder]   (default: site/_out)

Pages are HTML fragments in site/src/<lang>/<slug>.html. The first line of each fragment is
`<!-- title: Page title -->`. This script wraps them in the shared layout (sidebar, language
switch, theme) and copies site/assets/. Standard library only.
"""

import html
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OUT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "_out"
REPO = "https://github.com/Rede-CeresMC/Occator"

LANGS = {
    "en": {"name": "English", "other": "pt", "switch": "Português"},
    "pt": {"name": "Português", "other": "en", "switch": "English"},
}

# sidebar: (section title per language, [slugs])
NAV = [
    ({"en": "Introduction", "pt": "Introdução"}, ["index", "getting-started"]),
    ({"en": "Plugin API", "pt": "API de plugins"}, ["events", "player", "functions", "items-menus", "forms", "worlds", "entities", "tasks", "online"]),
    ({"en": "Mods", "pt": "Mods"}, ["mods"]),
    ({"en": "Under the hood", "pt": "Por dentro"}, ["internals", "limits"]),
    ({"en": "Server", "pt": "Servidor"}, ["console", "server", "commands", "anticheat", "performance", "roadmap"]),
]

UI = {
    "en": {
        "tagline": "Minecraft: Bedrock Edition server in Rust",
        "rustdoc": "Rust API reference (rustdoc)",
        "source": "Source on GitHub",
        "edit": "Edit this page",
        "prev": "Previous",
        "next": "Next",
        "theme": "Toggle theme",
        "menu": "Menu",
        "search": "Filter pages…",
    },
    "pt": {
        "tagline": "Servidor de Minecraft: Bedrock Edition em Rust",
        "rustdoc": "Referência Rust (rustdoc)",
        "source": "Código no GitHub",
        "edit": "Editar esta página",
        "prev": "Anterior",
        "next": "Próxima",
        "theme": "Trocar tema",
        "menu": "Menu",
        "search": "Filtrar páginas…",
    },
}

TITLE_RE = re.compile(r"^\s*<!--\s*title:\s*(.*?)\s*-->\s*\n", re.S)


def read_page(lang: str, slug: str) -> tuple[str, str]:
    text = (ROOT / "src" / lang / f"{slug}.html").read_text(encoding="utf-8")
    m = TITLE_RE.match(text)
    if not m:
        sys.exit(f"{lang}/{slug}.html: first line must be <!-- title: ... -->")
    return m.group(1), text[m.end():]


def slug_url(slug: str) -> str:
    return "index.html" if slug == "index" else f"{slug}.html"


def headings(body: str) -> list[tuple[str, str]]:
    """(id, text) of the h2 headings, for the 'on this page' list."""
    out = []
    for m in re.finditer(r'<h2 id="([^"]+)">(.*?)</h2>', body, re.S):
        out.append((m.group(1), re.sub(r"<[^>]+>", "", m.group(2))))
    return out


def layout(lang: str, slug: str, title: str, body: str, titles: dict[str, str], order: list[str]) -> str:
    ui = UI[lang]
    other = LANGS[lang]["other"]
    nav = []
    for section, slugs in NAV:
        nav.append(f'<p class="nav-section">{html.escape(section[lang])}</p><ul>')
        for s in slugs:
            cur = ' aria-current="page"' if s == slug else ""
            nav.append(f'<li><a href="{slug_url(s)}"{cur}>{html.escape(titles[s])}</a></li>')
        nav.append("</ul>")
    nav.append(f'<p class="nav-section">Rust</p><ul><li><a href="../rustdoc/ceres_plugin/index.html">{ui["rustdoc"]} ↗</a></li></ul>')

    toc = headings(body)
    toc_html = ""
    if len(toc) > 1:
        label = "On this page" if lang == "en" else "Nesta página"
        items = "".join(f'<li><a href="#{i}">{html.escape(t)}</a></li>' for i, t in toc)
        toc_html = f'<aside class="toc"><p>{label}</p><ul>{items}</ul></aside>'

    i = order.index(slug)
    pager = '<nav class="pager">'
    if i > 0:
        p = order[i - 1]
        pager += f'<a class="prev" href="{slug_url(p)}"><span>{ui["prev"]}</span>{html.escape(titles[p])}</a>'
    if i + 1 < len(order):
        n = order[i + 1]
        pager += f'<a class="next" href="{slug_url(n)}"><span>{ui["next"]}</span>{html.escape(titles[n])}</a>'
    pager += "</nav>"

    page_title = "Occator" if slug == "index" else f"{title} · Occator"
    return f"""<!doctype html>
<html lang="{'pt-BR' if lang == 'pt' else 'en'}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(page_title)}</title>
<meta name="description" content="{html.escape(ui['tagline'])}">
<link rel="icon" href="../assets/icon.svg" type="image/svg+xml">
<link rel="alternate" hreflang="{other}" href="../{other}/{slug_url(slug)}">
<link rel="stylesheet" href="../assets/style.css">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github.min.css" media="(prefers-color-scheme: light)" id="hl-light">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github-dark.min.css" media="(prefers-color-scheme: dark)" id="hl-dark">
<script>try{{var t=localStorage.getItem('occator-theme');if(t)document.documentElement.dataset.theme=t}}catch(e){{}}</script>
</head>
<body>
<header class="top">
  <button class="menu-btn" aria-label="{ui['menu']}" aria-expanded="false">☰</button>
  <a class="brand" href="index.html"><img src="../assets/icon.svg" alt="" width="28" height="28"><span>Occator</span></a>
  <span class="tagline">{html.escape(ui['tagline'])}</span>
  <span class="spacer"></span>
  <a class="lang" href="../{other}/{slug_url(slug)}" hreflang="{other}">{LANGS[lang]['switch']}</a>
  <button class="theme-btn" aria-label="{ui['theme']}" title="{ui['theme']}">◐</button>
  <a class="gh" href="{REPO}" aria-label="GitHub">GitHub</a>
</header>
<div class="layout">
<nav class="sidebar">
<input class="filter" type="search" placeholder="{ui['search']}" aria-label="{ui['search']}">
{''.join(nav)}
</nav>
<main>
<article>
<h1>{html.escape(title)}</h1>
{body}
</article>
{pager}
<footer><a href="{REPO}/edit/main/site/src/{lang}/{slug}.html">{ui['edit']}</a> · <a href="{REPO}">{ui['source']}</a> · GPL-3.0</footer>
</main>
{toc_html}
</div>
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/highlight.min.js"></script>
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/languages/rust.min.js"></script>
<script src="../assets/app.js"></script>
</body>
</html>
"""


def main() -> None:
    order = [s for _, slugs in NAV for s in slugs]
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "assets").mkdir(parents=True)
    for f in (ROOT / "assets").iterdir():
        shutil.copy(f, OUT / "assets" / f.name)
    for lang in LANGS:
        pages = {s: read_page(lang, s) for s in order}
        titles = {s: t for s, (t, _) in pages.items()}
        (OUT / lang).mkdir()
        for s, (title, body) in pages.items():
            (OUT / lang / slug_url(s)).write_text(layout(lang, s, title, body, titles, order), encoding="utf-8")
    # root: English, or Portuguese for browsers that prefer it
    (OUT / "index.html").write_text(
        """<!doctype html><html><head><meta charset="utf-8"><title>Occator</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="icon" href="assets/icon.svg" type="image/svg+xml">
<script>var l=(navigator.languages||[navigator.language||'']).join(',').toLowerCase();
location.replace((/(^|,)pt/.test(l)?'pt':'en')+'/index.html');</script>
<meta http-equiv="refresh" content="1;url=en/index.html"></head>
<body><p><a href="en/index.html">English</a> · <a href="pt/index.html">Português</a></p></body></html>
""",
        encoding="utf-8",
    )
    (OUT / ".nojekyll").write_text("")
    print(f"site written to {OUT} ({len(order)} pages x {len(LANGS)} languages)")


if __name__ == "__main__":
    main()
