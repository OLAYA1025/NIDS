"""Genera el PDF del informe técnico del NIDS a partir de su Markdown.

Uso, desde la raíz del repo (dependencias en requirements.txt):
    uv run --no-project --with-requirements scripts/informe-pdf/requirements.txt \
        python scripts/informe-pdf/build_informe.py docs/informe-proyecto.md
    Opciones: [-o salida.pdf] (por defecto docs/informe-proyecto.pdf)
              [--break-before 3] [--keep-html]

Las imágenes se resuelven relativas a la carpeta del .md (informe/figuras/...).
Los autores de la portada salen de "Autores: A, B, C." en la línea bajo el título.
El PDF lo imprime Edge o Chrome/Chromium sin ventana (NIDS_PDF_BROWSER para otra ruta); después se corrigen los marcadores
(PyMuPDF) y se informa de páginas, título y fuentes incrustadas.

Pasos:
  1. Markdown -> HTML (mistune), con figuras + pie, tablas, diagrama mermaid
     convertido a una cuadrícula HTML, índice y portada.
  2. Comprobación de desbordamiento horizontal (si algo es más ancho que la caja de
     texto, Chromium encoge todo el documento sin avisar).
  3. Impresión a PDF con Edge (A4, números de página con @page).
  4. Marcadores del PDF con los títulos limpios.

Para ver cómo queda cada página: .venv/Scripts/python layout_map.py salida.pdf
"""
import argparse
import html
import random
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

import mistune

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent


def find_browser() -> Path | None:
    """Navegador Chromium para imprimir: NIDS_PDF_BROWSER, Edge en Windows o el que haya en el PATH."""
    import os
    env = os.environ.get("NIDS_PDF_BROWSER")
    if env:
        return Path(env)
    edge_win = Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")
    if edge_win.exists():
        return edge_win
    for name in ("msedge", "microsoft-edge", "google-chrome", "chromium", "chromium-browser"):
        found = shutil.which(name)
        if found:
            return Path(found)
    return None


EDGE = find_browser()

# Color de acento por sección (número del ##): rojo = seguridad, azul = deep learning.
# Las que no aparecen van en negro.
SECCIONES_SEGURIDAD = {1, 2, 9, 10}
SECCIONES_DL = {3, 4, 5, 6, 7, 8}
# Secciones que empiezan en página nueva (se puede cambiar con --break-before).
SALTOS_POR_DEFECTO = "3"
# Nodos del diagrama que se resaltan en oscuro (por el inicio de su etiqueta).
DIAGRAMA_RESALTE = ("Modelo",)
# Datos de la portada.
PORTADA_TIPO = "Informe técnico"
PORTADA_CURSO = "Deep Learning 2026-2 · Universidad Nacional de Colombia"
PORTADA_FECHA = "11 de diciembre de 2026"
PIE_IZQUIERDO = "NIDS · Deep Learning 2026-2"


# Instancias estáticas que se sacan de las fuentes variables de fonts/.
# Chromium incrusta las fuentes variables como Type3 (contornos sin hinting); las
# estáticas van como TrueType normales. Se generan una vez en fonts/static/.
FUENTES = [
    # (familia CSS, fichero variable, estilo, peso, ejes fijos extra)
    ("Inter", "Inter-VF.ttf", "normal", 400, {"opsz": 14}),
    ("Inter", "Inter-VF.ttf", "normal", 500, {"opsz": 14}),
    ("Inter", "Inter-VF.ttf", "normal", 600, {"opsz": 14}),
    ("Inter", "Inter-VF.ttf", "normal", 700, {"opsz": 14}),
    ("Inter", "Inter-Italic-VF.ttf", "italic", 400, {"opsz": 14}),
    ("Inter", "Inter-Italic-VF.ttf", "italic", 600, {"opsz": 14}),
    ("Space Grotesk", "SpaceGrotesk-VF.ttf", "normal", 500, {}),
    ("Space Grotesk", "SpaceGrotesk-VF.ttf", "normal", 600, {}),
    ("Space Grotesk", "SpaceGrotesk-VF.ttf", "normal", 700, {}),
    ("Geist Mono", "GeistMono-VF.ttf", "normal", 400, {}),
    ("Geist Mono", "GeistMono-VF.ttf", "normal", 500, {}),
    ("Geist Mono", "GeistMono-VF.ttf", "normal", 600, {}),
]
NOMBRE_PESO = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}


def static_fonts() -> str:
    """Genera (si faltan) las instancias estáticas y devuelve sus @font-face."""
    src_dir, out_dir = HERE / "fonts", HERE / "fonts" / "static"
    out_dir.mkdir(exist_ok=True)
    css = []
    for family, vf, style, weight, extra in FUENTES:
        sub = NOMBRE_PESO[weight] + ("Italic" if style == "italic" else "")
        ps = f"{family.replace(' ', '')}-{sub}"
        out = out_dir / f"{ps}.ttf"
        if not out.exists():
            from fontTools.ttLib import TTFont
            from fontTools.varLib import instancer
            font = TTFont(src_dir / vf)
            inst = instancer.instantiateVariableFont(font, {"wght": weight, **extra})
            name = inst["name"]
            for rec in list(name.names):
                if rec.nameID in (1, 2, 3, 4, 6, 16, 17, 25):
                    name.removeNames(nameID=rec.nameID)
            name.setName(family, 1, 3, 1, 0x409)
            name.setName("Italic" if style == "italic" else "Regular", 2, 3, 1, 0x409)
            name.setName(f"{family} {sub}", 4, 3, 1, 0x409)
            name.setName(ps, 3, 3, 1, 0x409)
            name.setName(ps, 6, 3, 1, 0x409)
            name.setName(family, 16, 3, 1, 0x409)
            name.setName(sub, 17, 3, 1, 0x409)
            inst.save(out)
        css.append(f'@font-face {{ font-family: "{family}"; src: url("{out.as_uri()}") format("truetype"); '
                   f"font-weight: {weight}; font-style: {style}; }}")
    return "\n".join(css)


def nobreak_hyphens(doc: str) -> str:
    """Evita cortes de línea en palabras cortas con guion (Wi-Fi, CIC-IDS2017, 100-240)."""
    parts = re.split(r"(<[^>]+>)", doc)
    inside_pre = False
    for i, part in enumerate(parts):
        if part.startswith("<"):
            if re.match(r"<pre\b", part):
                inside_pre = True
            elif part.startswith("</pre"):
                inside_pre = False
            continue
        if inside_pre or "-" not in part:
            continue
        parts[i] = re.sub(r"(?<![\w-])[\w.,]{1,11}-[\w.,]{1,12}(?![\w-])",
                          lambda m: f'<span class="nw">{m.group(0)}</span>' if len(m.group(0)) <= 16 else m.group(0),
                          part)
    return "".join(parts)


def strip_tags(s: str) -> str:
    return html.unescape(re.sub(r"<[^>]+>", "", s)).strip()


def slugify(s: str) -> str:
    t = strip_tags(s).lower()
    t = re.sub(r"[^\w\- ]", "", t)
    return re.sub(r"\s+", "-", t).strip("-")


# ---------------------------------------------------------------- diagrama
NODE = r'(\w+)(?:\["(.*?)"\]|\{"(.*?)"\})?'
EDGE_RE = re.compile(rf'^{NODE}\s*(?:--\s*"(.*?)"\s*-->|-->)\s*{NODE}$')


def mermaid_flow(code: str) -> str | None:
    """Convierte un flowchart de mermaid casi lineal en una cuadrícula en serpentina.

    Devuelve None si el grafo no encaja (entonces se muestra como código)."""
    lines = [l.strip() for l in code.strip().splitlines()]
    if not lines or not re.match(r"^(flowchart|graph)\s+(LR|TB|TD|RL|BT)$", lines[0]):
        return None
    nodes, edges = {}, []

    def add(nid, rect, dec):
        if rect is not None:
            nodes[nid] = ("rect", rect)
        elif dec is not None:
            nodes[nid] = ("decision", dec)
        else:
            nodes.setdefault(nid, ("rect", nid))

    for l in lines[1:]:
        if not l:
            continue
        m = EDGE_RE.match(l)
        if not m:
            return None
        a, ar, ad, lab, b, br, bd = m.groups()
        add(a, ar, ad)
        add(b, br, bd)
        edges.append((a, b, lab))
    succ = {n: [] for n in nodes}
    indeg = {n: 0 for n in nodes}
    for a, b, lab in edges:
        succ[a].append((b, lab))
        indeg[b] += 1
    roots = [n for n in nodes if indeg[n] == 0]
    if len(roots) != 1:
        return None

    memo = {}

    def longest(n, seen=()):
        if n in seen:
            raise ValueError("ciclo")
        if n not in memo:
            best = [n]
            for b, _ in succ[n]:
                p = [n] + longest(b, seen + (n,))
                if len(p) > len(best):
                    best = p
            memo[n] = best
        return memo[n]

    try:
        main = longest(roots[0])
    except ValueError:
        return None
    label = {(a, b): lab for a, b, lab in edges}
    k = 5 if len(main) > 6 else len(main)
    pos = {}  # nodo -> (fila de nodos, columna 0..k-1)
    for i, n in enumerate(main):
        r, c = divmod(i, k)
        pos[n] = (r, c if r % 2 == 0 else k - 1 - c)
    taken = set(pos.values())
    branches = []
    for n in nodes:
        if n in pos:
            continue
        parents = [a for a, b, _ in edges if b == n]
        if len(parents) != 1 or parents[0] not in pos or succ[n]:
            return None
        pr, pc = pos[parents[0]]
        cell = (pr + 1, pc)
        if cell in taken:
            return None
        pos[n] = cell
        taken.add(cell)
        branches.append((parents[0], n))

    def node_html(n):
        kind, raw = nodes[n]
        parts = [p.strip() for p in re.split(r"<br\s*/?>", raw)]
        cls = ["node"]
        if kind == "decision":
            cls.append("decision")
            title, detail = " ".join(parts), ""
        else:
            title, detail = parts[0], " ".join(parts[1:])
        if any(title.startswith(p) for p in DIAGRAMA_RESALTE):
            cls.append("em")
        r, c = pos[n]
        out = f'<div class="{" ".join(cls)}" style="grid-row:{2 * r + 1};grid-column:{2 * c + 1}"><b>{html.escape(title)}</b>'
        if detail:
            out += f"<span>{html.escape(detail)}</span>"
        return out + "</div>"

    def lbl(t):
        return f'<span class="lbl">{html.escape(t)}</span>' if t else ""

    cells = [node_html(n) for n in nodes]
    # Flechas del camino principal y de las ramas.
    pairs = list(zip(main, main[1:])) + branches
    for a, b in pairs:
        (ra, ca), (rb, cb) = pos[a], pos[b]
        t = label.get((a, b))
        if ra == rb:
            d = "ltr" if cb > ca else "rtl"
            col = 2 * min(ca, cb) + 2
            cells.append(f'<div class="arr h {d}" style="grid-row:{2 * ra + 1};grid-column:{col}">{lbl(t)}<span class="line"></span></div>')
        elif ca == cb and rb == ra + 1:
            cells.append(f'<div class="arr v" style="grid-row:{2 * ra + 2};grid-column:{2 * ca + 1}">{lbl(t)}<span class="line"></span></div>')
        else:
            return None
    cols = " ".join(["1fr", "12mm"] * (k - 1) + ["1fr"])
    return f'<div class="flow" style="grid-template-columns:{cols}">{"".join(cells)}</div>'


# ---------------------------------------------------------------- Markdown
class Renderer(mistune.HTMLRenderer):
    def __init__(self, base: Path):
        super().__init__(escape=False)
        self.base = base

    def image(self, text, url, title=None):
        p = (self.base / url).resolve()
        if not p.exists():
            print(f"AVISO: no encuentro la imagen {p}", file=sys.stderr)
        return f'<img src="{p.as_uri()}" alt="{html.escape(text)}">'

    def block_code(self, code, info=None):
        lang = (info or "").strip().split()[0] if info else ""
        if lang == "mermaid":
            flow = mermaid_flow(code)
            if flow:
                return flow + "\n"
            print("AVISO: diagrama mermaid no reconocido; se muestra como código", file=sys.stderr)
        def tokens(text, shell=False):
            # Cada palabra en un span sin corte interno: las líneas largas solo se
            # parten en los espacios, nunca en el guion de "--steps".
            out, prev = [], None
            for t in re.split(r"(\s+)", text):
                if not t:
                    continue
                if t.isspace():
                    out.append(t)
                    continue
                is_cmd = shell and t in ("uv", "sudo") and prev in (None, "&&")
                out.append(f'<span class="t{" k" if is_cmd else ""}">{html.escape(t)}</span>')
                prev = t
            return "".join(out)

        out = []
        for line in code.rstrip("\n").split("\n"):
            if lang in ("bash", "sh", "shell", "zsh"):
                m = re.search(r"(^|\s)(#.*)$", line)
                cmd, com = (line[: m.start(2)], m.group(2)) if m else (line, "")
                line_html = tokens(cmd, shell=True)
                if com:
                    line_html += f'<span class="c">{tokens(com)}</span>'
            else:
                line_html = tokens(line)
            out.append(f'<span class="ln">{line_html or "&#8203;"}</span>')
        return f'<pre><code>{"".join(out)}</code></pre>\n'


NUMERIC = re.compile(r"^[\d\s.,±%()→−\-+]+$")


def fix_table(tbl: str, section: str) -> str:
    rows = re.findall(r"<tr>(.*?)</tr>", tbl, re.S)
    grid = [re.findall(r"<(t[hd])[^>]*>(.*?)</t[hd]>", r, re.S) for r in rows]
    head, body = grid[0], grid[1:]
    ncol = len(head)
    num = []
    for j in range(ncol):
        vals = [strip_tags(r[j][1]) for r in body if j < len(r) and strip_tags(r[j][1])]
        num.append(bool(vals) and all(NUMERIC.match(v) and re.search(r"\d", v) for v in vals))
    cls = ""
    h0 = strip_tags(head[0][1])
    if ncol == 2 and section == "0":
        cls = ' class="kv"'
    elif ncol == 2 and h0 == "Término":
        cls = ' class="terms"'
    # El div con display:flow-root alrededor de la tabla hace que Chromium respete
    # widows/orphans en el párrafo que la sigue (sin él, deja líneas viudas).
    out = [f'<div class="tw"><table{cls}><thead><tr>']
    for j, (_, c) in enumerate(head):
        out.append(f'<th{" class=\"num\"" if num[j] else ""}>{c}</th>')
    out.append("</tr></thead><tbody>")
    for r in body:
        allbold = all(re.fullmatch(r"\s*<strong>.*</strong>\s*", c, re.S) for _, c in r)
        out.append('<tr class="hl">' if allbold else "<tr>")
        for j, (_, c) in enumerate(r):
            k = "num" if j < ncol and num[j] else "short" if len(strip_tags(c)) <= 20 else ""
            out.append(f'<td{f" class=\"{k}\"" if k else ""}>{c}</td>')
        out.append("</tr>")
    out.append("</tbody></table></div>")
    return "".join(out)


def png_ratio(uri: str) -> float:
    p = Path(re.sub(r"^file:///", "", uri).replace("%20", " "))
    try:
        w, h = struct.unpack(">II", p.read_bytes()[16:24])
        return w / h
    except Exception:
        return 2.0


def caption_html(inner: str):
    """'<em>Figura N. texto</em> palabra <em>más</em>' -> (etiqueta, texto con cursivas invertidas)."""
    parts = re.split(r"(<em>.*?</em>)", inner, flags=re.S)
    out = []
    for p in parts:
        if p.startswith("<em>"):
            out.append(p[4:-5])
        elif p.strip():
            lead = p[: len(p) - len(p.lstrip())]
            trail = p[len(p.rstrip()):]
            out.append(f"{lead}<i>{p.strip()}</i>{trail}")
        else:
            out.append(p)
    text = "".join(out).strip()
    m = re.match(r"(Figura\s+\d+\.)\s*(.*)", text, re.S)
    return (m.group(1), m.group(2)) if m else ("", text)


def build_html(md_path: Path, breaks: set[str]) -> tuple[str, str]:
    md = md_path.read_text(encoding="utf-8")
    m = re.match(r"\A# (.+)\n+", md)
    if not m:
        sys.exit("El Markdown no empieza con un título '# ...'")
    full_title = m.group(1).strip()
    md = md[m.end():]
    colophon = ""
    m = re.match(r"\A(?!#)(.+?)\n\n", md, re.S)
    if m:
        colophon, md = m.group(1).strip(), md[m.end():]
    cover_title = full_title.split(":")[0].strip()
    # Autores para la portada, sacados de "Autores: A, B, C." en la línea bajo el título.
    # Si pone algo genérico en minúscula ("el equipo del proyecto"), la portada no lleva nombres.
    authors = []
    ma = re.search(r"Autores:\s*([^.]+)\.", colophon)
    if ma:
        names = [n.strip() for n in re.split(r",\s*|\s+y\s+", ma.group(1)) if n.strip()]
        if names and all(n[0].isupper() for n in names):
            authors = names

    render = mistune.create_markdown(renderer=Renderer(md_path.parent), plugins=["table", "strikethrough"])
    body = render(md)
    colophon_html = mistune.html(colophon).strip() if colophon else ""
    colophon_html = re.sub(r"^<p>|</p>$", "", colophon_html)

    # Figuras: imagen sola en su párrafo + párrafo siguiente "*Figura N. ...*".
    def figure(mm):
        src, alt, cap = mm.group(1), mm.group(2), mm.group(3)
        lab, txt = caption_html(cap) if cap else ("", "")
        narrow = " narrow" if png_ratio(src) < 1.6 else ""
        fc = f'<figcaption><span class="lbl">{lab}</span>{txt}</figcaption>' if cap else ""
        return f'<figure class="fig{narrow}"><img src="{src}" alt="{alt}">{fc}</figure>'

    body = re.sub(
        r'<p><img src="([^"]+)" alt="([^"]*)"></p>\s*(?:<p>(<em>Figura\s.*?)</p>)?',
        figure, body, flags=re.S)

    # Párrafos que presentan una tabla, lista, código o diagrama: no se separan de ellos.
    def leadin(mm):
        p = mm.group(1)
        return f'<p class="lead-in">{p}</p>' if strip_tags(p).endswith(":") else mm.group(0)
    body = re.sub(r'<p>((?:(?!</p>).)*?)</p>(?=\s*<(?:table|pre|ul|ol|div class="flow"))', leadin, body, flags=re.S)

    # Párrafos cortos (unas 3 líneas o menos): enteros en la misma página.
    def keep(mm):
        attrs, inner = mm.group(1), mm.group(2)
        if len(strip_tags(inner)) > 290:
            return mm.group(0)
        if 'class="' in attrs:
            attrs = attrs.replace('class="', 'class="keep ')
        else:
            attrs += ' class="keep"'
        return f"<p{attrs}>{inner}</p>"
    body = re.sub(r"<p((?: [^>]*)?)>((?:(?!</p>).)*)</p>", keep, body, flags=re.S)

    # Títulos: número aparte, ids, índice.
    toc = []

    def heading(mm):
        lvl, inner = mm.group(1), mm.group(2).strip()
        hid = slugify(inner)
        nm = re.match(r"^(\d+(?:\.\d+)*\.?)\s+(.*)$", inner, re.S)
        num, title = (nm.group(1), nm.group(2)) if nm else ("", inner)
        toc.append((int(lvl), num.rstrip("."), title, hid))
        numspan = f'<span class="num">{num}</span> ' if num else ""
        return f'<h{lvl} id="{hid}">{numspan}{title}</h{lvl}>'
    body = re.sub(r"<h([23])>(.*?)</h\1>", heading, body, flags=re.S)

    # Secciones por ## con su color de acento.
    chunks = re.split(r"(?=<h2 )", body)
    pre, chunks = chunks[0], chunks[1:]
    secs = [pre] if pre.strip() else []
    for ch in chunks:
        n = re.match(r'<h2 id="[^"]*"><span class="num">(\d+)', ch)
        num = n.group(1) if n else ""
        kind = "seg" if num and int(num) in SECCIONES_SEGURIDAD else "dl" if num and int(num) in SECCIONES_DL else ""
        nb = " newpage" if num in breaks else ""
        ch = re.sub(r"<table>.*?</table>", lambda t: fix_table(t.group(0), num), ch, flags=re.S)
        secs.append(f'<section class="sec {kind}{nb}">{ch}</section>')
    body = nobreak_hyphens("\n".join(secs))

    # Índice.
    items, cur = [], None
    for lvl, num, title, hid in toc:
        if lvl == 2:
            n = int(num) if num.isdigit() else -1
            acc = "var(--red)" if n in SECCIONES_SEGURIDAD else "var(--blue)" if n in SECCIONES_DL else "var(--ink)"
            cur = {"html": f'<a class="l2" href="#{hid}"><span class="n">{num}</span><span>{title}</span></a>', "acc": acc, "sub": []}
            items.append(cur)
        elif cur is not None:
            cur["sub"].append(f'<li><a class="l3" href="#{hid}"><span class="n">{num}</span><span>{title}</span></a></li>')
    toc_html = "".join(
        f'<li style="--acc:{it["acc"]}">{it["html"]}' + (f'<ol>{"".join(it["sub"])}</ol>' if it["sub"] else "") + "</li>"
        for it in items)

    font_css = static_fonts()
    css = (HERE / "informe.css").read_text(encoding="utf-8")
    css = css.replace('content: "NIDS · Deep Learning 2026-2";', f'content: "{PIE_IZQUIERDO}";')

    doc = f"""<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="utf-8">
<title>{html.escape(full_title)}</title>
<style>{font_css}
{css}</style>
</head>
<body>
<section class="cover">
  <div class="top">
    <h1>{html.escape(cover_title)}</h1>
    <div class="bar"><span class="r"></span><span class="b"></span></div>
    <p class="kind">{PORTADA_TIPO}</p>
    {('<ul class="authors">' + "".join(f"<li>{html.escape(n)}</li>" for n in authors) + "</ul>") if authors else ""}
  </div>
  <div class="motif">{cover_motif()}</div>
  <div class="foot">
    <p class="course">{PORTADA_CURSO}</p>
    <p class="date">{PORTADA_FECHA}</p>
  </div>
</section>
<nav class="toc">
  <h1>Índice</h1>
  <ol>{toc_html}</ol>
  {f'<p class="colophon">{colophon_html}</p>' if colophon_html else ''}
</nav>
<main>
{body}
</main>
</body>
</html>
"""
    outline = [(1, cover_title), (1, "Índice")] + [
        (1 if lvl == 2 else 2, f"{num}{'.' if lvl == 2 and num else ''} {strip_tags(title)}".strip())
        for lvl, num, title, _ in toc]
    return doc, full_title, outline


def fix_outline(pdf: Path, outline: list[tuple[int, str]]) -> None:
    """Chromium genera marcadores con texto duplicado en los títulos que caen arriba de
    una página y sin espacios en los saltos de línea. Se conservan sus destinos y se
    ponen los títulos limpios del Markdown."""
    try:
        import pymupdf
    except ImportError:
        print("AVISO: sin pymupdf no se corrigen los marcadores del PDF", file=sys.stderr)
        return
    d = pymupdf.open(str(pdf))
    toc = d.get_toc(simple=False)
    if len(toc) != len(outline):
        print(f"AVISO: {len(toc)} marcadores de Chromium y {len(outline)} títulos; se dejan como están",
              file=sys.stderr)
        d.close()
        return
    d.set_toc([[lvl, title, e[2], e[3]] for (lvl, title), e in zip(outline, toc)])
    tmp = pdf.with_suffix(".tmp.pdf")
    d.save(str(tmp), garbage=1, deflate=True)
    d.close()
    tmp.replace(pdf)


def cover_motif() -> str:
    """Franja de 'tráfico': barras grises de alturas variables con una ráfaga en rojo."""
    rnd = random.Random(7)
    n, w, gap, hmax = 120, 3.0, 2.2, 110
    bars = []
    level = 26.0
    for i in range(n):
        level += rnd.uniform(-6, 6)
        level = max(8, min(46, level))
        h = level * rnd.uniform(.5, 1.0)
        color = "#D5DAE1"
        if 74 <= i < 89:
            h = rnd.uniform(62, hmax)
            color = "#D92D3A"
        elif i in (17, 41, 103):
            color = "#2563C9"
            h = max(h, 34)
        x = i * (w + gap)
        bars.append(f'<rect x="{x:.1f}" y="{hmax - h:.1f}" width="{w}" height="{h:.1f}" fill="{color}"/>')
    width = n * (w + gap) - gap
    base = f'<rect x="0" y="{hmax + 3}" width="{width:.1f}" height="0.8" fill="#111418"/>'
    return f'<svg viewBox="0 0 {width:.1f} {hmax + 4}" xmlns="http://www.w3.org/2000/svg">{"".join(bars)}{base}</svg>'


PROBE = """<style>main, nav.toc { width: 168mm; }</style><script>
addEventListener('load', () => {
  const out = [];
  for (const box of document.querySelectorAll('main, nav.toc, section.cover')) {
    const W = box.getBoundingClientRect().right;
    for (const el of box.querySelectorAll('*')) {
      const r = el.getBoundingClientRect();
      if (r.right > W + 0.5) out.push(el.tagName.toLowerCase() + '.' + el.className + ' (+' + Math.round(r.right - W) + ' px): ' + (el.textContent || '').trim().slice(0, 70));
    }
  }
  const pre = document.createElement('pre'); pre.id = 'probe'; pre.textContent = out.join('\\n') || 'NONE';
  document.body.appendChild(pre);
});
</script></body>"""


def edge_cmd(profile: Path) -> list[str]:
    return [str(EDGE), "--headless", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
            "--disable-extensions", "--disable-sync", f"--user-data-dir={profile}"]


def check_overflow(doc: str) -> bool:
    """Si algo es más ancho que la caja de texto, Chromium encoge TODO el documento al
    imprimir. Lo detectamos antes maquetando en pantalla con el ancho útil de A4."""
    build = HERE / "build"
    probe = build / "probe.html"
    probe.write_text(doc.replace("</body>", PROBE), encoding="utf-8")
    profile = build / "edge-profile-probe"
    res = subprocess.run(edge_cmd(profile) + ["--window-size=1000,1200", "--virtual-time-budget=3000",
                                              "--dump-dom", probe.as_uri()],
                         capture_output=True, timeout=120)
    shutil.rmtree(profile, ignore_errors=True)
    probe.unlink()
    m = re.search(r'<pre id="probe">(.*?)</pre>', res.stdout.decode("utf-8", "replace"), re.S)
    if not m:
        print("AVISO: no se pudo comprobar el desbordamiento horizontal", file=sys.stderr)
        return True
    found = html.unescape(m.group(1)).strip()
    if found != "NONE":
        print("AVISO: estos elementos se salen del ancho de la página (Chromium encogerá todo):", file=sys.stderr)
        for line in found.splitlines()[:20]:
            print("   ", line, file=sys.stderr)
        return False
    return True


def print_pdf(html_file: Path, pdf: Path) -> None:
    if EDGE is None or not EDGE.exists():
        sys.exit("No encuentro Edge ni Chrome/Chromium: indica la ruta en NIDS_PDF_BROWSER")
    profile = HERE / "build" / "edge-profile"
    pdf.parent.mkdir(parents=True, exist_ok=True)
    if pdf.exists():
        pdf.unlink()
    cmd = edge_cmd(profile) + [
           "--no-pdf-header-footer", "--generate-pdf-document-outline",
           "--virtual-time-budget=5000", f"--print-to-pdf={pdf}", html_file.as_uri()]
    subprocess.run(cmd, check=False, capture_output=True, timeout=180)
    shutil.rmtree(profile, ignore_errors=True)
    if not pdf.exists():
        sys.exit("Edge no generó el PDF")


def report(pdf: Path, title: str) -> None:
    try:
        import pypdf
    except ImportError:
        print(f"PDF: {pdf}")
        return
    r = pypdf.PdfReader(str(pdf))
    fonts = set()
    for page in r.pages:
        res = page.get("/Resources") or {}
        for f in (res.get("/Font") or {}).values():
            f = f.get_object()
            fonts.add(f"{f.get('/BaseFont')} ({f.get('/Subtype')})")
    print(f"PDF: {pdf}")
    print(f"Páginas: {len(r.pages)}")
    print(f"Título en metadatos: {r.metadata.title if r.metadata else None!r}")
    print("Fuentes incrustadas:")
    for f in sorted(fonts):
        print("  ", f)
    if r.metadata and r.metadata.title != title:
        print("AVISO: el título de los metadatos no coincide", file=sys.stderr)


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("md", type=Path, help="ruta de informe-proyecto.md")
    ap.add_argument("-o", "--out", type=Path, default=REPO / "docs" / "informe-proyecto.pdf")
    ap.add_argument("--break-before", default=SALTOS_POR_DEFECTO,
                    help="números de sección (##) que empiezan en página nueva, separados por comas")
    ap.add_argument("--keep-html", action="store_true", help="conserva build/informe.html")
    a = ap.parse_args()
    breaks = {s.strip() for s in a.break_before.split(",") if s.strip()}
    doc, title, outline = build_html(a.md.resolve(), breaks)
    build = HERE / "build"
    build.mkdir(exist_ok=True)
    hf = build / "informe.html"
    hf.write_text(doc, encoding="utf-8")
    check_overflow(doc)
    print_pdf(hf, a.out.resolve())
    fix_outline(a.out.resolve(), outline)
    if not a.keep_html:
        hf.unlink()
        try:
            build.rmdir()
        except OSError:
            pass
    report(a.out.resolve(), title)


if __name__ == "__main__":
    main()
