#!/usr/bin/env python3
"""Build the website: site/content -> site/out.

    python3 site/build.py [--base /cutelang/] [--out DIR]

Markdown is converted by pandoc, not by a Python module in a venv: pandoc is one
package on the developer's machine and on the CI runner, and needs no download
or pinned requirements file. Code fences are cut out before pandoc sees the text
and highlighted here.

All links between pages and assets are relative, so the site works under any
prefix. The one exception is 404.html, which a server shows at any depth, so its
links start with --base.
"""

import argparse
import html
import os
import posixpath
import re
import shutil
import subprocess
import sys
from html.parser import HTMLParser
from pathlib import Path

SITE = Path(__file__).resolve().parent
ROOT = SITE.parent
CONTENT = SITE / "content"
REPO_URL = "https://github.com/xmonader/cutelang"
LANGUAGES = {"cute", "output", "text", "sh", "cmake", "cpp", "qml", "make", "json", "ini"}
FENCE_INFOS = (LANGUAGES - {"cute"}) | {"cute", "cute error", "cute part"}
# Sections in navigation order; ordered ones get previous and next links.
SECTIONS = {"tour": "Tour", "features": "Features", "apps": "Apps", "reference": "Reference"}
# The description of a section whose folder has no index.md.
SECTION_SUMMARIES = {
    "tour": "Fifteen short steps from hello world to a to-do app with a window, each with an exercise.",
    "features": "What the language does for you, one topic per page, each with programs you can compile.",
    "apps": "Programs written in Cute, with screenshots.",
    "reference": "The language described construct by construct.",
}
SEQUENTIAL = {"tour", "reference"}
TOP_PAGES = {"install": "Install"}
ASSETS = ("style.css", "demo.js", "favicon.svg")
# Words that are keywords only where a declaration or clause starts. The reserved
# words come from the parser at build time; these are checked against it.
CONTEXTUAL = (
    "as background child cleanup deinit init interface on override owned private prop "
    "setup signal slot test tree weak"
).split()


CURRENT = ' aria-current="page"'


class BuildError(Exception):
    pass


class Fence:
    def __init__(self, info, body, line, indent):
        self.info, self.body, self.line, self.indent = info, body, line, indent


def split_fences(text, path):
    """Return the text with each code fence replaced by a marker, and the fences."""
    out, fences = [], []
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        opening = re.match(r"^( *)(`{3,}|~{3,})\s*(.*?)\s*$", lines[i])
        if not opening:
            out.append(lines[i])
            i += 1
            continue
        indent, ticks, info = opening.groups()
        if ticks[0] == "`" and "`" in info:     # inline code at the start of a line
            out.append(lines[i])
            i += 1
            continue
        start = i + 1
        i += 1
        body = []
        closing = re.compile(rf"^ *{ticks[0]}{{{len(ticks)},}}\s*$")
        while i < len(lines) and not closing.match(lines[i]):
            body.append(lines[i][len(indent):] if lines[i].startswith(indent) else lines[i].lstrip(" "))
            i += 1
        if i == len(lines):
            raise BuildError(f"{path}:{start}: code fence is not closed")
        i += 1
        if info not in FENCE_INFOS:
            raise BuildError(f"{path}:{start}: unknown code fence `{info}`")
        out += ["", f"{indent}<!--fence:{len(fences)}-->", ""]
        fences.append(Fence(info, "\n".join(body) + "\n", start, indent))
    return "\n".join(out), fences


def front_matter(text, path):
    match = re.match(r"^---\n(.*?)\n---\n", text, re.S)
    if not match:
        raise BuildError(f"{path}: missing front matter")
    meta = {}
    for line in match.group(1).split("\n"):
        key, sep, value = line.partition(":")
        if not sep:
            raise BuildError(f"{path}: front matter line without `:`: {line}")
        value = value.strip()
        if len(value) > 1 and value[0] == value[-1] and value[0] in "\"'":
            value = value[1:-1]
        meta[key.strip()] = value
    for key in ("title", "summary"):
        if not meta.get(key):
            raise BuildError(f"{path}: front matter needs `{key}`")
    # Keep the line numbers of the body equal to those of the file.
    return meta, "\n" * match.group(0).count("\n") + text[match.end():]


def reserved_words():
    parser = (ROOT / "crates/cutec/src/parser.rs").read_text()
    table = re.search(r"const RESERVED: &\[&str\] = &\[(.*?)\];", parser, re.S)
    if not table:
        raise BuildError("parser.rs no longer has the RESERVED table; update build.py")
    missing = [w for w in CONTEXTUAL if f'"{w}"' not in parser]
    if missing:
        raise BuildError(f"parser.rs does not know these words: {missing}")
    return set(re.findall(r'"(\w+)"', table.group(1)))


TOKEN = re.compile(
    r"(?P<comment>//[^\n]*|/\*.*?\*/)"
    r'|(?P<raw>r"[^"\n]*")'
    r'|(?P<string>"(?:\\.|\{(?:[^{}"\n]|"(?:\\.|[^"\\\n])*")*\}|[^"\\\n])*")'
    r"|(?P<number>\b(?:0[xX][0-9a-fA-F_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)\b)"
    r"|(?P<attribute>@\w+)"
    r"|(?P<word>[A-Za-z_]\w*)",
    re.S,
)


def span(kind, text):
    return f'<span class="{kind}">{html.escape(text, quote=False)}</span>'


def highlight_cute(code, reserved):
    out, position, previous_word = [], 0, ""
    for match in TOKEN.finditer(code):
        out.append(html.escape(code[position:match.start()], quote=False))
        position = match.end()
        kind, text = match.lastgroup, match.group()
        if kind == "string":
            out.append(highlight_string(text, reserved))
        elif kind == "word":
            before = code[:match.start()].rstrip(" ")
            after = code[match.end():].lstrip(" ")
            member = before.endswith(".") and not before.endswith("..")
            if text in reserved and not member:
                out.append(span("k", text))
            elif text in CONTEXTUAL and not member and re.match(r'[A-Za-z_"{(]', after):
                out.append(span("k", text))
            elif previous_word == "fn":
                out.append(span("f", text))
            elif text[0].isupper():
                out.append(span("t", text))
            else:
                out.append(html.escape(text))
            previous_word = text
        else:
            classes = {"comment": "c", "raw": "s", "number": "n", "attribute": "k"}
            out.append(span(classes[kind], text))
    out.append(html.escape(code[position:], quote=False))
    return "".join(out)


def highlight_string(text, reserved):
    """A string, with the expressions inside `{...}` shown as code."""
    out, last = [], 0
    for part in re.finditer(r'\\.|\{((?:[^{}"]|"(?:\\.|[^"\\])*")*)\}', text):
        if part.group(1) is None:
            continue
        out.append(span("s", text[last:part.start() + 1]))
        out.append(f'<span class="i">{highlight_cute(part.group(1), reserved)}</span>')
        last = part.end() - 1
    out.append(span("s", text[last:]))
    return "".join(out)


def render_fence(fence, reserved, previous):
    language = fence.info.split()[0]
    code = fence.body.rstrip("\n")
    body = highlight_cute(code, reserved) if language == "cute" else html.escape(code, quote=False)
    label, kind = None, language
    if fence.info == "cute error":
        label, kind = "Does not compile", "refused"
    elif fence.info == "cute part":
        label = "Part of a program"
    elif language == "output":
        label = "Output"
    elif language == "text" and previous == "cute error":
        label, kind = "What cutec prints", "message"
    elif language in ("cmake", "qml", "make"):
        label = {"cmake": "CMake", "qml": "QML", "make": "Makefile"}[language]
    caption = f"<figcaption>{label}</figcaption>" if label else ""
    return f'<figure class="code {kind}">{caption}<pre tabindex="0"><code>{body}</code></pre></figure>'


def pandoc(markdown, path):
    done = subprocess.run(
        ["pandoc", "-f", "gfm", "-t", "html5", "--wrap=none"], input=markdown, capture_output=True, text=True
    )
    if done.returncode or done.stderr.strip():
        raise BuildError(f"{path}: pandoc: {done.stderr.strip()}")
    return done.stdout


def check_pandoc():
    if not shutil.which("pandoc"):
        raise BuildError("pandoc is not installed (apt install pandoc)")
    version = subprocess.run(["pandoc", "--version"], capture_output=True, text=True).stdout.split()[1]
    if int(version.split(".")[0]) < 3:
        raise BuildError(f"pandoc 3 or newer is needed, found {version}")


class Page:
    def __init__(self, source, out, section, meta, body):
        self.source, self.out, self.section = source, out, section
        self.title, self.summary, self.body = meta.get("title"), meta.get("summary"), body


def load_pages():
    pages = []
    for source in sorted(CONTENT.rglob("*.md")):
        relative = source.relative_to(CONTENT)
        meta, body = front_matter(source.read_text(), source)
        if len(relative.parts) == 1:
            section, out = None, relative.stem + ".html"
        elif len(relative.parts) == 2 and relative.parts[0] in SECTIONS:
            section = relative.parts[0]
            name = relative.stem
            if name != "index":
                numbered = re.match(r"^(\d+)-(.+)$", name)
                if not numbered:
                    raise BuildError(f"{source}: the file name needs a number, as in 01-{name}.md")
                name = numbered.group(2)
            out = f"{section}/{name}.html"
        else:
            raise BuildError(f"{source}: unexpected place in site/content")
        pages.append(Page(source, out, section, meta, body))
    outs = [p.out for p in pages]
    for out in outs:
        if outs.count(out) > 1:
            raise BuildError(f"two content files give {out}")
    if "index.html" not in outs:
        raise BuildError("site/content/index.md is missing")
    return pages


def relative(target, page_out):
    return posixpath.relpath(target, posixpath.dirname(page_out) or ".")


def rewrite_links(body, page, by_source):
    """Turn links to Markdown files and to content images into output addresses."""

    def rewrite(match):
        attribute, url = match.group(1), html.unescape(match.group(2))
        if re.match(r"^[a-z]+:|^#", url):
            return match.group(0)
        path, sep, anchor = url.partition("#")
        target = Path(os.path.normpath(page.source.parent / path))
        if path.endswith(".md"):
            if target not in by_source:
                raise BuildError(f"{page.source}: link to a page that does not exist: {url}")
            out = by_source[target]
        else:
            if not target.is_file() or CONTENT / "img" not in target.parents:
                raise BuildError(f"{page.source}: missing file: {url}")
            out = target.relative_to(CONTENT).as_posix()
        return f'{attribute}="{html.escape(relative(out, page.out) + sep + anchor)}"'

    return re.sub(r'(href|src)="([^"]*)"', rewrite, body)


def render_body(page, reserved, by_source):
    markdown, fences = split_fences(page.body, page.source)
    body = pandoc(markdown, page.source)
    body = rewrite_links(body, page, by_source)

    def fill(match):
        index = int(match.group(1))
        previous = fences[index - 1].info if index else None
        return render_fence(fences[index], reserved, previous)

    body, count = re.subn(r"<!--fence:(\d+)-->", fill, body)
    if count != len(fences):
        raise BuildError(f"{page.source}: a code fence was lost in conversion")
    if page.out != "index.html" and re.search(r"<h1[ >]", body):
        raise BuildError(f"{page.source}: headings start at ##")
    # A picture alone in a paragraph becomes a figure with its own box.
    body = re.sub(r"<p>(<img [^>]*>)</p>", r'<figure class="shot">\1</figure>', body)
    body = re.sub(r"<figure>\s*(<img [^>]*>)\s*<figcaption[^>]*>.*?</figcaption>\s*</figure>",
                  r'<figure class="shot">\1</figure>', body, flags=re.S)
    for image in re.findall(r"<img [^>]*>", body):
        if not re.search(r'alt="[^"]+"', image):
            raise BuildError(f"{page.source}: a picture without alt text: {image}")
    return body.replace("<table>", '<div class="table" tabindex="0"><table>').replace("</table>", "</table></div>")


def section_pages(pages, section):
    return sorted((p for p in pages if p.section == section and p.source.stem != "index"), key=lambda p: p.source.name)


def navigation(pages, page_out, prefix, current):
    present = [(s, title) for s, title in SECTIONS.items() if section_pages(pages, s)]
    links = [(f"{s}/index.html", title, s == current) for s, title in present]
    links += [(f"{name}.html", title, page_out == f"{name}.html") for name, title in TOP_PAGES.items()
              if any(p.out == f"{name}.html" for p in pages)]
    items = "".join(
        f'<li><a href="{prefix(url)}"{CURRENT if here else ""}>{title}</a></li>'
        for url, title, here in links
    )
    return (
        f'<nav class="top" aria-label="Site"><a class="brand" href="{prefix("index.html")}">'
        f'<img src="{prefix("favicon.svg")}" alt="" width="30" height="30">Cute</a>'
        f'<ul>{items}<li><a href="{REPO_URL}">GitHub</a></li></ul></nav>'
    )


def sidebar(pages, section, page_out, prefix):
    entries = "".join(
        f'<li><a href="{prefix(p.out)}"{CURRENT if p.out == page_out else ""}>'
        f"{html.escape(p.title)}</a></li>"
        for p in section_pages(pages, section)
    )
    index = f"{section}/index.html"
    here = CURRENT if page_out == index else ""
    return (
        f'<nav class="side" id="contents" aria-label="{SECTIONS[section]}">'
        f'<a class="root" href="{prefix(index)}"{here}>{SECTIONS[section]}</a><ul class="tree">{entries}</ul></nav>'
    )


def pager(pages, page, prefix):
    if page.section not in SEQUENTIAL or page.source.stem == "index":
        return ""
    order = section_pages(pages, page.section)
    at = order.index(page)
    links = []
    for offset, word, kind in ((-1, "Previous", "prev"), (1, "Next", "next")):
        if 0 <= at + offset < len(order):
            other = order[at + offset]
            links.append(
                f'<a class="{kind}" rel="{kind}" href="{prefix(other.out)}"><span>{word}</span> '
                f"{html.escape(other.title)}</a>"
            )
    return f'<nav class="pager" aria-label="Previous and next">{"".join(links)}</nav>'


def contents_of(body):
    """Links to the headings of a long page, shown beside it when there is room."""
    headings = re.findall(r'<h2 id="([^"]+)">(.*?)</h2>', body, re.S)
    if len(headings) < 3:
        return ""
    items = "".join(f'<li><a href="#{anchor}">{text}</a></li>' for anchor, text in headings)
    return f'<nav class="toc" aria-label="On this page"><p>On this page</p><ul>{items}</ul></nav>'


def document(title, summary, prefix, header, main, classes):
    script = f'\n<script src="{prefix("demo.js")}"></script>' if classes == "landing" else ""
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)}</title>
<meta name="description" content="{html.escape(summary)}">
<meta name="color-scheme" content="light dark">
<link rel="icon" href="{prefix("favicon.svg")}" type="image/svg+xml">
<link rel="stylesheet" href="{prefix("style.css")}">
</head>
<body class="{classes}">
<a class="skip" href="#main">Skip to the text</a>
<header>{header}</header>
{main}
<footer><div>
<p>Cute is alpha software for Linux, under the MIT license. It is an independent project, not affiliated with The Qt Company.</p>
<ul><li><a href="{prefix("install.html")}">Install</a></li><li><a href="{prefix("docs.html")}">Design documents</a></li>
<li><a href="{REPO_URL}/issues">Report a problem</a></li><li><a href="{REPO_URL}">GitHub</a></li></ul>
</div></footer>{script}
</body>
</html>
"""


def render_page(pages, page, body):
    prefix = lambda url: relative(url, page.out)
    heading = f"<h1>{html.escape(page.title)}</h1>"
    if page.out == "index.html":
        article = f'<main id="main">{body}</main>'
        classes = "landing"
    else:
        article = (
            f'<main id="main"><article>{step(pages, page)}{heading}{body}{listing(pages, page, prefix)}</article>'
            f"{pager(pages, page, prefix)}</main>"
        )
        classes = "plain"
        if page.source.stem == "index":
            classes = f"overview {page.section}"
        elif page.section:
            jump = '<a class="jump" href="#contents">All pages of this section</a>'
            article = article.replace("<article>", "<article>" + jump, 1)
            side = sidebar(pages, page.section, page.out, prefix)
            article = f'<div class="layout">{side}{article}{contents_of(body)}</div>'
            classes = f"sectioned {page.section}"
    title = "Cute: a language for Qt 6" if page.out == "index.html" else f"{page.title} - Cute"
    header = navigation(pages, page.out, prefix, page.section)
    return document(title, page.summary, prefix, header, article, classes)


def step(pages, page):
    if page.section != "tour" or page.source.stem == "index":
        return ""
    order = section_pages(pages, "tour")
    return f'<p class="step">Step {order.index(page) + 1} of {len(order)}</p>'


def listing(pages, page, prefix):
    """The pages of a section, listed on its index page."""
    if not page.section or page.source.stem != "index":
        return ""
    # The reference has its own index, in groups.
    if page.section == "reference" and page.body.strip():
        return ""
    items = []
    for p in section_pages(pages, page.section):
        thumb = ""
        picture = re.search(r"!\[([^\]]*)\]\(([^)]+)\)", p.body)
        if page.section == "apps" and picture:
            name = posixpath.basename(picture.group(2))
            thumb = f'<img src="{prefix("img/" + name)}" alt="{html.escape(picture.group(1))}" loading="lazy">'
        items.append(
            f'<li><a href="{prefix(p.out)}">{thumb}<strong>{html.escape(p.title)}</strong></a>'
            f"<p>{html.escape(p.summary)}</p></li>"
        )
    kind = "ol" if page.section == "tour" else "ul"
    return f'<{kind} class="listing {page.section}">{"".join(items)}</{kind}>'


def add_section_indexes(pages):
    for section, title in SECTIONS.items():
        if section_pages(pages, section) and not any(p.out == f"{section}/index.html" for p in pages):
            meta = {"title": title, "summary": SECTION_SUMMARIES[section]}
            source = CONTENT / section / "index.md"
            pages.append(Page(source, f"{section}/index.html", section, meta, SECTION_SUMMARIES[section] + "\n"))


def not_found(pages, base):
    prefix = lambda url: base + url
    main = (
        '<main id="main"><article><h1>Page not found</h1>'
        "<p>There is no page at this address. The navigation bar above lists the parts of the site.</p>"
        f'<p><a href="{prefix("index.html")}">Go to the front page</a></p></article></main>'
    )
    header = navigation(pages, "404.html", prefix, None)
    return document("Page not found - Cute", "There is no page at this address.", prefix, header, main, "plain")


class Collector(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.links = set(), []

    def handle_starttag(self, tag, attrs):
        for name, value in attrs:
            if name == "id":
                if value in self.ids:
                    raise BuildError(f"the id `{value}` appears twice in one page")
                self.ids.add(value)
            elif name in ("href", "src") and value is not None:
                self.links.append(value)


def check_stylesheet(out):
    for url in re.findall(r"url\(([^)]+)\)", (out / "style.css").read_text()):
        if not (out / url.strip("\"'")).is_file():
            raise BuildError(f"style.css: missing file: {url}")


def check_links(out, base):
    parsed = {}
    for path in out.rglob("*.html"):
        collector = Collector()
        collector.feed(path.read_text())
        parsed[path.relative_to(out).as_posix()] = collector
    for name, collector in parsed.items():
        for url in collector.links:
            if url.startswith("data:"):
                continue
            if url.startswith(REPO_URL):
                inside = re.match(rf"{REPO_URL}/(?:blob|tree)/master/([^#?]+)", url)
                if inside and not (ROOT / inside.group(1)).exists():
                    raise BuildError(f"{name}: no such file in the repository: {url}")
                continue
            if re.match(r"^[a-z]+:|^//", url):
                continue
            path, _, anchor = url.partition("#")
            if name == "404.html" and path.startswith(base):
                target = path[len(base):]
            elif path.startswith("/"):
                raise BuildError(f"{name}: an address that depends on the prefix: {url}")
            else:
                target = posixpath.normpath(posixpath.join(posixpath.dirname(name), path)) if path else name
            if not (out / target).is_file():
                raise BuildError(f"{name}: broken link: {url}")
            if anchor and (target not in parsed or anchor not in parsed[target].ids):
                raise BuildError(f"{name}: broken anchor: {url}")


def build(out, base):
    check_pandoc()
    reserved = reserved_words()
    pages = load_pages()
    add_section_indexes(pages)
    by_source = {p.source: p.out for p in pages}
    if out.exists():
        if any(out.iterdir()) and not (out / ".cute-site").exists():
            raise BuildError(f"{out} is not empty and was not made by this script")
        shutil.rmtree(out)
    out.mkdir(parents=True)
    (out / ".cute-site").touch()
    (out / ".nojekyll").touch()
    for asset in ASSETS:
        shutil.copy(SITE / asset, out / asset)
    shutil.copytree(SITE / "fonts", out / "fonts")
    check_stylesheet(out)
    if (CONTENT / "img").is_dir():
        shutil.copytree(CONTENT / "img", out / "img")
    for page in pages:
        body = render_body(page, reserved, by_source) if page.body.strip() else ""
        target = out / page.out
        target.parent.mkdir(exist_ok=True)
        target.write_text(render_page(pages, page, body))
    (out / "404.html").write_text(not_found(pages, base))
    check_links(out, base)
    return len(pages) + 1


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=SITE / "out")
    parser.add_argument("--base", default="/cutelang/", help="prefix of the published site, for 404.html")
    args = parser.parse_args()
    base = "/" + args.base.strip("/") + "/" if args.base.strip("/") else "/"
    try:
        count = build(args.out.resolve(), base)
    except BuildError as error:
        print(f"build.py: {error}", file=sys.stderr)
        return 1
    print(f"built {count} pages in {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
