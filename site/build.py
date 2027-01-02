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

# sidebar: (section title per language, [slugs])
NAV = [
    ({"en": "Introduction", "pt": "Introdução"}, ["docs", "getting-started", "publish"]),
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
<link rel="alternate" hreflang="{other}" href="../{other}/{slug_url(slug)}">
<link rel="stylesheet" href="../assets/style.css">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github.min.css" media="(prefers-color-scheme: light)" id="hl-light">
<link rel="stylesheet" href="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/styles/github-dark.min.css" media="(prefers-color-scheme: dark)" id="hl-dark">
<script>try{{var t=localStorage.getItem('occator-theme');if(t)document.documentElement.dataset.theme=t}}catch(e){{}}</script>
</head>
<body class="{kind}">
<header class="top">
  {side}<a class="brand" href="index.html"><img src="../assets/icon.svg" alt="" width="28" height="28"><span>Occator</span></a>
  <nav class="parts">{links}</nav>
  <span class="spacer"></span>
  <a class="lang" href="../{other}/{slug_url(slug)}" hreflang="{other}">{LANGS[lang]['switch']}</a>
  <button class="theme-btn" aria-label="{ui['theme']}" title="{ui['theme']}">◐</button>
  <a class="gh" href="{REPO}" aria-label="GitHub">GitHub</a>
</header>
{inside}
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/highlight.min.js"></script>
<script src="https://cdnjs.cloudflare.com/ajax/libs/highlight.js/11.9.0/languages/rust.min.js"></script>
<script src="../assets/app.js"></script>
</body>
</html>
"""


def foot(lang: str) -> str:
    ui = UI[lang]
    parts = "".join(f'<a href="{slug_url(s)}">{ui[s]}</a>' for s in ("docs", "plugins", "download"))
    return f'<footer class="end"><nav>{parts}<a href="publish.html">{"Publish a plugin" if lang == "en" else "Publicar um plugin"}</a><a href="roadmap.html">Roadmap</a><a href="{REPO}">GitHub</a><a href="{REPO}/issues">Issues</a></nav><p>Occator {VERSION} · GPL-3.0 · {ui["not_mojang"]}</p></footer>'


def wide(lang: str, slug: str, title: str, body: str, kind: str, about: str = "") -> str:
    """A page without the sidebar."""
    return shell(lang, slug, title, f"<main class=wide>\n{body}\n</main>\n{foot(lang)}", kind, about)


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

    inside = f"""<div class="layout">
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
        "cats": {"minigame": "Minigames", "pvp": "PvP", "economy": "Economy", "admin": "Administration", "chat": "Chat", "worlds": "Worlds", "cosmetics": "Cosmetics", "utility": "Utilities", "library": "Libraries"},
    },
    "pt": {
        "by": "por", "download": "download", "downloads": "downloads", "star": "estrela", "stars": "estrelas", "updated": "Atualizado em", "version": "Versão", "license": "Licença", "category": "Categoria",
        "needs": "Precisa de", "occator": "Feito para o Occator", "get": "Baixar", "source": "Código-fonte", "report": "Avisar de um problema", "how": "Como instalar",
        "how1": "Extraia o <code>{zip}</code> dentro da pasta <code>plugins/</code> do servidor.", "how2": "Digite <code>/reload</code>. Não precisa reiniciar.",
        "none": "Sem download aqui: o autor ainda não fez um release com <code>{zip}</code>. O código está no GitHub.", "older": "Todas as versões", "official": "Oficial",
        "alone": "Feito pelo autor e não revisado pela equipe do Occator. Cada plugin roda isolado, sem acesso aos seus arquivos nem à rede além do que o servidor dá a ele.",
        "more": "Mais de {who}", "since": "No GitHub desde {d}", "theirs": "Plugins de {who}", "profile": "Perfil no GitHub",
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
    hue = zlib.crc32(p["name"].lower().encode()) % 360
    return f'<span class="face" style="--h:{hue}" aria-hidden="true">{html.escape(p["name"][0].upper())}</span>'


def tile(lang: str, p: dict) -> str:
    t, e = TXT[lang], html.escape
    text = " ".join([p["name"], p["description"][lang], *p["authors"], p["owner"]["login"]]).lower()
    mark = f'<i class="mark">{t["official"]}</i>' if p["official"] else ""
    return (
        f'<a class="tile" href="{plugin_url(p)}" data-c="{e(p["category"])}" data-t="{e(text)}" data-d="{p["downloads"]}" data-s="{p["stars"]}" data-u="{e(p["updated"])}">{face(p)}'
        f'<b>{e(p["name"])}{mark}</b><small>{t["by"]} {e(", ".join(p["authors"]))}</small><span>{e(p["description"][lang])}</span>'
        f'<em>{t["cats"][p["category"]]} · {p["downloads"]} {t["download" if p["downloads"] == 1 else "downloads"]} · {p["stars"]} {t["star" if p["stars"] == 1 else "stars"]}</em></a>'
    )


def plugin_page(lang: str, p: dict, all_of: list[dict]) -> str:
    t, e, o, file = TXT[lang], html.escape, p["owner"], html.escape(p["name"]) + ".zip"
    d = p["download"]
    button = f'<a class="go" href="{e(d["url"])}">{t["get"]} {e(p["version"])}<small>{size(d["size"])}</small></a>' if d else ""
    how = f'<ol><li>{t["how1"].format(zip=file)}</li><li>{t["how2"]}</li></ol><p class="sum">SHA-256 <code>{d["sha256"]}</code></p>' if d else f'<p>{t["none"].format(zip=file)}</p>'
    facts = [(t["version"], e(p["version"])), (t["category"], t["cats"][p["category"]]), (t["license"], e(p["license"])), (t["updated"], e(p["updated"]))]
    if p["occator"]:
        facts.append((t["occator"], e(p["occator"])))
    if p["needs"]:
        known = {x["name"].lower(): x for x in all_of}
        facts.append((t["needs"], ", ".join(f'<a href="{plugin_url(known[n.lower()])}">{e(n)}</a>' if n.lower() in known else e(n) for n in p["needs"])))
    facts += [(t["downloads"].capitalize(), str(p["downloads"])), (t["stars"].capitalize(), str(p["stars"]))]
    more = [x for x in all_of if x["owner"]["login"] == o["login"] and x is not p][:3]
    return f"""<section class="sheet">
<div class="title">{face(p)}<div><h1>{e(p["name"])}</h1><p>{e(p["description"][lang])}</p></div>{button}</div>
<div class="two"><article class="readme">{lang == "pt" and p.get("readme_pt") or p["readme"]}</article>
<aside>
<h2>{t["how"]}</h2>{how}
<a class="who" href="{author_url(o["login"])}"><img src="{e(o["avatar"])}" alt="" width="44" height="44"><span>{e(", ".join(p["authors"]))}<small>@{e(o["login"])}</small></span></a>
<dl>{"".join(f"<dt>{k}</dt><dd>{v}</dd>" for k, v in facts)}</dl>
<p><a href="{e(p["url"])}">{t["source"]}</a>{f' · <a href="{e(p["url"])}/issues">{t["report"]}</a>' if p["issues"] else ""}</p>
{f'<h2>{t["older"]}</h2><ul class="old">' + "".join(f'<li><a href="{e(v["url"])}">{e(v["tag"])}</a> <small>{e(v["date"])}</small></li>' for v in p["versions"]) + "</ul>" if p["versions"] else ""}
{"" if p["official"] else f'<p class="alone">{t["alone"]}</p>'}
</aside></div>
{f'<h2>{t["more"].format(who=e(o["name"]))}</h2><div class="tiles">{"".join(tile(lang, x) for x in more)}</div>' if more else ""}
</section>"""


def author_page(lang: str, theirs: list[dict]) -> str:
    t, e, o = TXT[lang], html.escape, theirs[0]["owner"]
    return f"""<section class="sheet"><div class="title"><img class="face round" src="{e(o["avatar"])}" alt="" width="88" height="88"><div><h1>{e(o["name"])}</h1>
<p>{e(o["about"])}</p><p><a href="{e(o["url"])}">@{e(o["login"])}</a> · {t["since"].format(d=e(o["since"][:4]))} · {sum(p["downloads"] for p in theirs)} {t["downloads"]}</p></div></div>
<h2>{t["theirs"].format(who=e(o["name"]))}</h2><div class="tiles">{"".join(tile(lang, p) for p in theirs)}</div></section>"""


def main() -> None:
    order = [s for _, slugs in NAV for s in slugs]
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
        put = lambda body: re.sub(r"\{\{([A-Z]+)\}\}", lambda m: fill[m[1]], body)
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
