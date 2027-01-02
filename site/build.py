#!/usr/bin/env python3
"""Builds the Occator documentation site (GitHub Pages).

Usage: python3 site/build.py [output folder]   (default: site/_out)

Pages are HTML fragments in site/src/<lang>/<slug>.html. The first line of each fragment is
`<!-- title: Page title -->`. This script wraps them in the shared layout (sidebar, language
switch, theme) and copies site/assets/. Standard library only.

The plugin gallery, a page for each plugin and one for each author come from site/plugins.json, which
site/plugins.py makes out of what people publish on GitHub. Without that file the gallery is empty.
"""

import html
import json
import re
import shutil
import sys
import zlib
from pathlib import Path

from plugins import CATEGORIES, NOTE, SAY

ROOT = Path(__file__).resolve().parent
OUT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "_out"
REPO = "https://github.com/Rede-CeresMC/Occator"
BASE = "https://github.com/Rede-CeresMC/Occator-Plugin-Base"
VERSION = re.search(r'^version = "(.+?)"', (ROOT.parent / "Cargo.toml").read_text(), re.M).group(1)

LANGS = {
    "en": {"name": "English", "other": "pt", "switch": "Português"},
    "pt": {"name": "Português", "other": "en", "switch": "English"},
}

# sidebar: (drawing, section title per language, [slugs])
NAV = [
    ("play", {"en": "Introduction", "pt": "Introdução"}, ["docs", "getting-started", "publish"]),
    ("plug", {"en": "Plugin API", "pt": "API de plugins"}, ["events", "player", "functions", "items-menus", "forms", "worlds", "entities", "tasks", "online"]),
    ("cube", {"en": "Mods", "pt": "Mods"}, ["mods"]),
    ("cpu", {"en": "Under the hood", "pt": "Por dentro"}, ["internals", "limits"]),
    ("terminal", {"en": "Server", "pt": "Servidor"}, ["console", "server", "commands", "anticheat", "performance", "roadmap"]),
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
        "docs": "Documentation", "plugins": "Plugins", "download": "Download",
        "not_mojang": "Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.",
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
        "docs": "Documentação", "plugins": "Plugins", "download": "Baixar",
        "not_mojang": "Não é um produto oficial do Minecraft. Não é aprovado pela Mojang ou pela Microsoft, nem ligado a elas.",
    },
}

# line drawings of 24 by 24, ours
ICONS = {
    "shield": '<path d="M12 3 5 6v5c0 4.6 2.9 8 7 10 4.1-2 7-5.4 7-10V6z"/><path d="m9 12 2.2 2.2L15.5 10"/>',
    "eye": '<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>',
    "cube": '<path d="m12 3 8 4.5v9L12 21l-8-4.500v-9z"/><path d="M4 7.500 12 12l8-4.500M12 12v9"/>',
    "layers": '<path d="m12 3 9 5-9 5-9-5z"/><path d="m3 12.500 9 5 9-5"/><path d="m3 17 9 5 9-5" opacity=".5"/>',
    "link": '<rect x="2.500" y="8" width="7" height="8" rx="2"/><rect x="14.500" y="8" width="7" height="8" rx="2"/><path d="M9.500 12h5"/>',
    "key": '<circle cx="8" cy="15" r="4.500"/><path d="m11.500 11.500 8-8M16 7l3 3M13.500 9.500l2 2"/>',
    "play": '<circle cx="12" cy="12" r="9"/><path d="M10 8.500v7l5.500-3.500z"/>',
    "bolt": '<path d="M13 3 5 13.500h6L10.500 21 19 10.500h-6z"/>',
    "user": '<circle cx="12" cy="8" r="4"/><path d="M4.500 20.500c.8-4 3.800-6 7.500-6s6.700 2 7.500 6"/>',
    "grid": '<rect x="3.500" y="3.500" width="7" height="7" rx="1.500"/><rect x="13.500" y="3.500" width="7" height="7" rx="1.500"/><rect x="3.500" y="13.500" width="7" height="7" rx="1.500"/><rect x="13.500" y="13.500" width="7" height="7" rx="1.500"/>',
    "form": '<rect x="4" y="3.500" width="16" height="17" rx="2.500"/><path d="M8 8.500h8M8 12.500h8M8 16.500h4"/>',
    "cpu": '<rect x="6" y="6" width="12" height="12" rx="2"/><path d="M10 10h4v4h-4zM9 2.500V6M15 2.500V6M9 18v3.500M15 18v3.500M2.500 9H6M2.500 15H6M18 9h3.500M18 15h3.500"/>',
    "chart": '<path d="M4 4v16h16"/><path d="m7.500 15 3.500-4.500 3 2.500 5-6.500"/>',
    "flag": '<path d="M5 21V4M5 4.500c4.500-2.500 7 2.500 14 0v9c-7 2.500-9.500-2.500-14 0"/>',
    "terminal": '<rect x="2.500" y="4" width="19" height="16" rx="2.500"/><path d="m6.500 9 3 3-3 3M12.500 15h5"/>',
    "window": '<rect x="2.500" y="4" width="19" height="16" rx="2.500"/><path d="M2.500 9h19M6 6.500h.01M9 6.500h.01"/>',
    "book": '<path d="M12 6c-2-1.700-5-2-8.500-2v14c3.500 0 6.500.3 8.500 2 2-1.700 5-2 8.500-2V4C17 4 14 4.300 12 6zM12 6v14"/>',
    "plug": '<path d="M9 3v5M15 3v5M6 8h12v3.500a6 6 0 0 1-12 0zM12 17.500V21"/>',
}


def icon(name: str) -> str:
    return f'<svg class="icon" viewBox="0 0 24 24" aria-hidden="true">{ICONS[name]}</svg>'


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

def shell(lang: str, slug: str, title: str, inside: str, kind: str, about: str = "") -> str:
    """What every page has around it. `kind`: docs, plugins, download or home, the part of the site."""
    ui = UI[lang]
    other = LANGS[lang]["other"]
    page_title = "Occator" if slug == "index" else f"{title} · Occator"
    links = "".join(
        f'<a href="{slug_url(s)}"{" aria-current=true" if s == kind else ""}>{ui[s]}</a>' for s in ("docs", "plugins", "download")
    )
    side = '<button class="menu-btn" aria-label="{}" aria-expanded="false">☰</button>\n  '.format(ui["menu"]) if kind == "docs" else ""
    return f"""<!doctype html>
<html lang="{'pt-BR' if lang == 'pt' else 'en'}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(page_title)}</title>
<meta name="description" content="{html.escape(about or ui['tagline'])}">
<meta property="og:title" content="{html.escape(page_title)}">
<meta property="og:description" content="{html.escape(about or ui['tagline'])}">
<link rel="icon" href="../assets/icon.svg" type="image/svg+xml">
<link rel="preload" href="../assets/hanken-latin.woff2" as="font" type="font/woff2" crossorigin>
<link rel="alternate" hreflang="{other}" href="../{other}/{slug_url(slug)}">
<link rel="stylesheet" href="../assets/style.css">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github.min.css" media="(prefers-color-scheme: light)" id="hl-light">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github-dark.min.css" media="(prefers-color-scheme: dark)" id="hl-dark">
<script>document.documentElement.classList.add('js');try{{var t=localStorage.getItem('occator-theme');if(t)document.documentElement.dataset.theme=t}}catch(e){{}}</script>
</head>
<body class="{kind}">
<header class="top{" night" if kind == "home" else ""}">
  {side}<a class="brand" href="index.html"><img src="../assets/icon.svg" alt="" width="28" height="28"><span>Occator</span></a>
  <nav class="parts">{links}</nav>
  <span class="spacer"></span>
  <a class="lang" href="../{other}/{slug_url(slug)}" hreflang="{other}">{LANGS[lang]['switch']}</a>
  <button class="theme-btn" aria-label="{ui['theme']}" title="{ui['theme']}">◐</button>
  <a class="gh" href="{REPO}" aria-label="GitHub"><svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="m8.500 7-5 5 5 5M15.500 7l5 5-5 5"/></svg><span>GitHub</span></a>
</header>
{inside}
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/highlight.min.js"></script>
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/languages/rust.min.js"></script>
<script src="../assets/app.js"></script>
</body>
</html>
"""


def foot(lang: str) -> str:
    ui, en = UI[lang], lang == "en"
    col = lambda title, links: f"<nav><b>{title}</b>" + "".join(f'<a href="{u}">{t}</a>' for u, t in links) + "</nav>"
    return (
        f'<footer class="end"><div class="in"><div><a class="brand" href="index.html"><img src="../assets/icon.svg" alt="" width="28" height="28"><span>Occator {VERSION}</span></a><p>{ui["tagline"]}. GPL-3.0.</p><p>{ui["not_mojang"]}</p></div>'
        + col("Server" if en else "Servidor", [("download.html", ui["download"]), ("server.html", "Running a server" if en else "Rodando o servidor"), ("commands.html", "Commands" if en else "Comandos"), ("performance.html", "Performance" if en else "Desempenho")])
        + col("Plugins", [("plugins.html", "All plugins" if en else "Todos os plugins"), ("getting-started.html", "Getting started" if en else "Começando"), ("publish.html", "Publish a plugin" if en else "Publicar um plugin"), ("docs.html", ui["docs"])])
        + col("Project" if en else "Projeto", [(REPO, "GitHub"), (f"{REPO}/issues", "Issues"), (f"{REPO}/releases", "Releases"), ("roadmap.html", "Roadmap")])
        + "</div></footer>"
    )


def wide(lang: str, slug: str, title: str, body: str, kind: str, about: str = "") -> str:
    """A page without the sidebar."""
    return shell(lang, slug, title, f"<main class=wide>\n{body}\n</main>\n{foot(lang)}", kind, about)


def layout(lang: str, slug: str, title: str, body: str, titles: dict[str, str], order: list[str]) -> str:
    ui = UI[lang]
    other = LANGS[lang]["other"]
    nav = []
    for drawing, section, slugs in NAV:
        nav.append(f'<p class="nav-section">{icon(drawing)}{html.escape(section[lang])}</p><ul>')
        for s in slugs:
            cur = ' aria-current="page"' if s == slug else ""
            nav.append(f'<li><a href="{slug_url(s)}"{cur}>{html.escape(titles[s])}</a></li>')
        nav.append("</ul>")
    nav.append(f'<p class="nav-section">{icon("book")}Rust</p><ul><li><a href="../rustdoc/ceres_plugin/index.html">{ui["rustdoc"]} ↗</a></li></ul>')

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

    inside = f"""<div class="layout">
<nav class="sidebar">
<input class="filter field" type="search" placeholder="{ui['search']}" aria-label="{ui['search']}">
{''.join(nav)}
</nav>
<main>
<article>
{"" if "<h1>" in body else f'<p class="crumb">{html.escape(next(n[lang] for _, n, slugs in NAV if slug in slugs))}</p><h1>{html.escape(title)}</h1>'}
{body}
</article>
{pager}
<footer><a href="{REPO}/edit/main/site/src/{lang}/{slug}.html">{ui['edit']}</a> · <a href="{REPO}">{ui['source']}</a> · GPL-3.0<br>{ui['not_mojang']}</footer>
</main>
{toc_html}
</div>"""
    return shell(lang, slug, title, inside, "docs")


def size(n: int) -> str:
    return f"{n / 1048576:.1f} MB" if n >= 1048576 else f"{max(1, n // 1024)} KB"


TXT = {
    "en": {
        "by": "by", "download": "download", "downloads": "downloads", "star": "star", "stars": "stars", "updated": "Updated", "version": "Version", "license": "License", "category": "Category",
        "needs": "Needs", "occator": "Made for Occator", "get": "Download", "source": "Source code", "report": "Report a problem", "how": "How to install",
        "how1": "Unpack <code>{zip}</code> inside the <code>plugins/</code> folder of your server.", "how2": "Type <code>/reload</code>. Nothing else has to be restarted.",
        "none": "No download here: the author has not made a release with <code>{zip}</code> yet. The source is on GitHub.", "older": "Every version", "official": "Official",
        "alone": "Made by its author and not reviewed by the Occator team. Each plugin runs isolated, without access to your files or network beyond what the server gives it.",
        "more": "More from {who}", "since": "On GitHub since {d}", "theirs": "Plugins of {who}", "profile": "Profile on GitHub",
        "overview": "Overview", "find": "Find a command", "nothing": "Nothing found with this word.", "next": "Next", "prev": "Previous", "files": "Files and versions", "copied": "Copied", "details": "Details",
        "cats": {"minigame": "Minigames", "pvp": "PvP", "economy": "Economy", "admin": "Administration", "chat": "Chat", "worlds": "Worlds", "cosmetics": "Cosmetics", "utility": "Utilities", "library": "Libraries"},
    },
    "pt": {
        "by": "por", "download": "download", "downloads": "downloads", "star": "estrela", "stars": "estrelas", "updated": "Atualizado em", "version": "Versão", "license": "Licença", "category": "Categoria",
        "needs": "Precisa de", "occator": "Feito para o Occator", "get": "Baixar", "source": "Código-fonte", "report": "Avisar de um problema", "how": "Como instalar",
        "how1": "Extraia o <code>{zip}</code> dentro da pasta <code>plugins/</code> do servidor.", "how2": "Digite <code>/reload</code>. Não precisa reiniciar.",
        "none": "Sem download aqui: o autor ainda não fez um release com <code>{zip}</code>. O código está no GitHub.", "older": "Todas as versões", "official": "Oficial",
        "alone": "Feito pelo autor e não revisado pela equipe do Occator. Cada plugin roda isolado, sem acesso aos seus arquivos nem à rede além do que o servidor dá a ele.",
        "more": "Mais de {who}", "since": "No GitHub desde {d}", "theirs": "Plugins de {who}", "profile": "Perfil no GitHub",
        "overview": "Visão geral", "find": "Procurar um comando", "nothing": "Nada encontrado com essa palavra.", "next": "Próxima", "prev": "Anterior", "files": "Arquivos e versões", "copied": "Copiado", "details": "Detalhes",
        "cats": {"minigame": "Minigames", "pvp": "PvP", "economy": "Economia", "admin": "Administração", "chat": "Chat", "worlds": "Mundos", "cosmetics": "Cosméticos", "utility": "Utilidades", "library": "Bibliotecas"},
    },
}


def plugin_url(p: dict) -> str:
    return f"plugin-{p['name'].lower()}.html"


def author_url(login: str) -> str:
    return f"author-{login.lower()}.html"


def face(p: dict) -> str:
    """The icon, or the first letter on a colour that is always the same for that name."""
    if p.get("icon"):
        return f'<img class="face" src="{html.escape(p["icon"])}" alt="" width="64" height="64">'
    return f'<span class="face" style="--h:{hue(p)}" aria-hidden="true">{html.escape(p["name"][0].upper())}</span>'


def hue(p: dict) -> int:
    return zlib.crc32(p["name"].lower().encode()) % 360


def text_of(lang: str, p: dict) -> str:
    return lang == "pt" and p.get("readme_pt") or p["readme"]


def cover(p: dict) -> str:
    """The first picture of its page, when it is kept in the repository; or the icon."""
    for url, width in re.findall(r'<img src="(https://raw\.githubusercontent\.com/[^"]+)"[^>]*?(?: width="(\d+)")?>', p["readme"]):
        if f"/{p['repo']}/".lower() in url.lower() and not (width and int(width) < 300):
            return f'<span class="cover" style="--h:{hue(p)}"><img src="{url}" alt="" loading="lazy"></span>'
    return f'<span class="cover" style="--h:{hue(p)}">{face(p)}</span>'


def tile(lang: str, p: dict) -> str:
    t, e = TXT[lang], html.escape
    text = " ".join([p["name"], p["description"][lang], *p["authors"], p["owner"]["login"]]).lower()
    mark = f'<i class="mark">{t["official"]}</i>' if p["official"] else ""
    return (
        f'<a class="tile" href="{plugin_url(p)}" data-c="{e(p["category"])}" data-t="{e(text)}" data-d="{p["downloads"]}" data-s="{p["stars"]}" data-u="{e(p["updated"])}">{cover(p)}<span class="about">{face(p)}'
        f'<b>{e(p["name"])}{mark}</b><small>{t["by"]} {e(", ".join(p["authors"]))}</small><span class="says">{e(p["description"][lang])}</span>'
        f'<em>{t["cats"][p["category"]]} · {p["downloads"]} {t["download" if p["downloads"] == 1 else "downloads"]} · {p["stars"]} {t["star" if p["stars"] == 1 else "stars"]}</em></span></a>'
    )


def pieces(text: str, first: str) -> list[dict]:
    """The README cut at its headings, each piece with the name GitHub gives to its anchor. `group`: a heading
    of the first level, which only names the pieces after it when it has no text of its own."""
    text = re.sub(r'<a(?: href="#[^"]*")?></a>', "", text)
    cut = re.split(r"<h2( class=top)?>(.*?)</h2>", text, flags=re.S)
    out, used = [{"id": "overview", "title": first, "body": cut[0], "group": None}], {"overview"}
    for n in range(1, len(cut), 3):
        title, body = re.sub(r"<[^>]+>", "", cut[n + 1]).strip(), cut[n + 2]
        if cut[n] and len(out) == 1 and not out[0]["body"].strip():
            # the name of the plugin, already on the page, and the links to the other languages
            out[0]["body"] = re.sub(r"^\s*<p>(?:(?!</p>).)*README\.(?:pt\.)?md(?:(?!</p>).)*</p>", "", body, count=1, flags=re.S)
            continue
        slug = re.sub(r"[^\w\- ]", "", html.unescape(title).lower()).replace(" ", "-") or "part"
        name, i = slug, 1
        while name in used:
            name, i = f"{slug}-{i}", i + 1
        used.add(name)
        out.append({"id": name, "title": title, "body": body, "group": title if cut[n] and not body.strip() else None})
    for p in out:
        # tables of three columns are lists of commands: what is typed, what it does, an example
        def table(m):
            return f'<div class="cmds table-wrap">{m[0]}</div>' if len(re.findall(r"<th>", m[0].split("</thead>")[0])) == 3 else m[0]
        p["body"] = re.sub(r"<table>.*?</table>", table, p["body"], flags=re.S)
    return out


def plugin_page(lang: str, p: dict, all_of: list[dict]) -> str:
    t, e, o, file = TXT[lang], html.escape, p["owner"], html.escape(p["name"]) + ".zip"
    d = p["download"]
    button = f'<a class="go" href="{e(d["url"])}">{t["get"]} {e(p["version"])}<small>{file} · {size(d["size"])}</small></a>' if d else ""
    how = f'<ol><li>{t["how1"].format(zip=file)}</li><li>{t["how2"]}</li></ol><p class="sum">SHA-256 <code>{d["sha256"]}</code></p>' if d else f'<p>{t["none"].format(zip=file)}</p>'
    facts = [(t["category"], t["cats"][p["category"]]), (t["license"], e(p["license"])), (t["updated"], e(p["updated"]))]
    if p["needs"]:
        known = {x["name"].lower(): x for x in all_of}
        facts.append((t["needs"], ", ".join(f'<a href="{plugin_url(known[n.lower()])}">{e(n)}</a>' if n.lower() in known else e(n) for n in p["needs"])))
    line = [f'{t["by"]} <b>{e(", ".join(p["authors"]))}</b>', f'{t["version"]} <b>{e(p["version"])}</b>'] + ([f'{t["occator"]} <b>{e(p["occator"])}</b>'] if p["occator"] else [])
    line += [f'<b>{p["downloads"]}</b> {t["download" if p["downloads"] == 1 else "downloads"]}', f'<b>{p["stars"]}</b> {t["star" if p["stars"] == 1 else "stars"]}']
    versions = "".join(f'<li><a href="{e(v["url"])}">{e(v["tag"])}</a> <small>{e(v["date"])}</small></li>' for v in p["versions"])
    box = f"""<div class="about-box"><div><h2>{t["how"]}</h2>{how}</div><div><h2>{t["details"]}</h2>
<a class="who" href="{author_url(o["login"])}"><img src="{e(o["avatar"])}" alt="" width="44" height="44"><span>{e(", ".join(p["authors"]))}<small>@{e(o["login"])}</small></span></a>
<dl>{"".join(f"<dt>{k}</dt><dd>{v}</dd>" for k, v in facts)}</dl>
{f'<h2>{t["older"]}</h2><ul class="old">{versions}</ul>' if len(p["versions"]) > 1 else ""}{"" if p["official"] else f'<p class="alone">{t["alone"]}</p>'}</div></div>"""
    parts = pieces(text_of(lang, p), t["overview"])
    shown = [x for x in parts if not x["group"]]
    long = len(shown) > 7
    if long:
        menu = "".join(f'<li class="group">{x["title"]}</li>' if x["group"] else f'<li><a href="#{x["id"]}"{" aria-current=true" if x is shown[0] else ""}>{x["title"]}</a></li>' for x in parts)
        body = ""
        for i, x in enumerate(shown):
            turn = "".join(f'<a class="{c}" href="#{y["id"]}"><span>{t[c]}</span>{y["title"]}</a>' for c, y in (("prev", shown[i - 1] if i else None), ("next", shown[i + 1] if i + 1 < len(shown) else None)) if y)
            head = "" if i == 0 else f'<h2>{x["title"]}</h2>'
            body += f'<section class="piece{" on" if i == 0 else ""}" id="{x["id"]}">{head}{x["body"]}{box if i == 0 else ""}<nav class="next-part">{turn}</nav></section>'
        inside = f"""<div class="plug-body"><nav class="plug-nav"><input class="field" id="look" type="search" placeholder="{t["find"]}" aria-label="{t["find"]}"><ul>{menu}</ul></nav>
<article class="readme">{body}<p class="nothing" id="nothing" hidden>{t["nothing"]}</p></article></div>"""
    else:
        body = "".join(("" if i == 0 else f'<h2 id="{x["id"]}">{x["title"]}</h2>') + x["body"] for i, x in enumerate(parts))
        inside = f'<section class="sheet short"><article class="readme">{body}{box}</article></section>'
    more = [x for x in all_of if x["owner"]["login"] == o["login"] and x is not p][:3]
    return f"""<section class="plug-head night stars"><div class="in">{face(p)}<div><h1>{e(p["name"])}{f'<i class="mark">{t["official"]}</i>' if p["official"] else ""}</h1><p>{e(p["description"][lang])}</p>
<ul class="facts">{"".join(f"<li>{x}</li>" for x in line)}</ul></div>
<div class="plug-go">{button}<a class="go line" href="{e(p["url"])}">{t["source"]}</a></div></div></section>
{inside}
{f'<section class="more"><h2>{t["more"].format(who=e(o["name"]))}</h2><div class="tiles">{"".join(tile(lang, x) for x in more)}</div></section>' if more else ""}"""


def author_page(lang: str, theirs: list[dict]) -> str:
    t, e, o = TXT[lang], html.escape, theirs[0]["owner"]
    return f"""<section class="sheet"><div class="title"><img class="face round" src="{e(o["avatar"])}" alt="" width="88" height="88"><div><h1>{e(o["name"])}</h1>
<p>{e(o["about"])}</p><p><a href="{e(o["url"])}">@{e(o["login"])}</a> · {t["since"].format(d=e(o["since"][:4]))} · {sum(p["downloads"] for p in theirs)} {t["downloads"]}</p></div></div>
<h2>{t["theirs"].format(who=e(o["name"]))}</h2><div class="tiles">{"".join(tile(lang, p) for p in theirs)}</div></section>"""


def main() -> None:
    order = [s for _, _, slugs in NAV for s in slugs]
    made = ROOT / "plugins.json"
    found = json.loads(made.read_text(encoding="utf-8")) if made.exists() else {"plugins": [], "waiting": []}
    if OUT.exists():
        shutil.rmtree(OUT)
    (OUT / "assets").mkdir(parents=True)
    for f in (ROOT / "assets").iterdir():
        shutil.copy(f, OUT / "assets" / f.name)
    for lang in LANGS:
        pages = {s: read_page(lang, s) for s in order}
        t, listed = TXT[lang], found["plugins"]
        say = 1 if lang == "pt" else 0
        waiting = "".join(f'<li><a href="{html.escape(w["url"])}">{html.escape(w["repo"])}</a>: {html.escape("; ".join(SAY[m][say] for m in w["missing"]))}</li>' for w in found["waiting"])
        notes = "".join(f'<li><a href="{html.escape(p["url"])}">{html.escape(p["repo"])}</a>: {html.escape("; ".join(NOTE[n][say].format(name=p["name"]) for n in p["notes"]))}</li>' for p in listed if p["notes"])
        fill = {
            "VERSION": VERSION, "REPO": REPO, "BASE": BASE, "COUNT": str(len(listed)),
            "TILES": "".join(tile(lang, p) for p in listed), "FEW": "".join(tile(lang, p) for p in listed[:3]),
            "CATS": "".join(f'<button type="button" data-c="{c}">{t["cats"][c]}</button>' for c in CATEGORIES if any(p["category"] == c for p in listed)),
            "CATEGORIES": ", ".join(f"<code>{c}</code>" for c in CATEGORIES), "WAITING": f"<ul>{waiting}{notes}</ul>" if waiting or notes else "",
        }
        put = lambda body: re.sub(r"\{\{(?:([A-Z]+)|icon:([a-z]+))\}\}", lambda m: icon(m[2]) if m[2] else fill[m[1]], body)
        pages = {s: (title, put(body)) for s, (title, body) in pages.items()}
        titles = {s: t for s, (t, _) in pages.items()}
        (OUT / lang).mkdir()
        for s in ("index", "plugins", "download"):
            title, body = read_page(lang, s)
            (OUT / lang / slug_url(s)).write_text(wide(lang, s, title, put(body), "home" if s == "index" else s), encoding="utf-8")
        for p in listed:
            (OUT / lang / plugin_url(p)).write_text(wide(lang, plugin_url(p)[:-5], p["name"], plugin_page(lang, p, listed), "plugins", p["description"][lang]), encoding="utf-8")
        for login in {p["owner"]["login"] for p in listed}:
            theirs = [p for p in listed if p["owner"]["login"] == login]
            (OUT / lang / author_url(login)).write_text(wide(lang, author_url(login)[:-5], theirs[0]["owner"]["name"], author_page(lang, theirs), "plugins"), encoding="utf-8")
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
    (OUT / "plugins.json").write_text(json.dumps(found, ensure_ascii=False), encoding="utf-8")
    print(f"site written to {OUT} ({len(order)} pages x {len(LANGS)} languages)")


if __name__ == "__main__":
    main()
