"""Mapa rápido del PDF: dónde empieza cada sección y cuánto se llena cada página."""
import re, sys
import pymupdf
d = pymupdf.open(sys.argv[1])
H = d[0].rect.height
bottom_limit = H - 24 * 72 / 25.4  # margen inferior
for i, p in enumerate(d):
    blocks = [b for b in p.get_text("dict")["blocks"]]
    ys = [b["bbox"][3] for b in blocks if b["bbox"][3] < bottom_limit]
    imgs = [b for b in blocks if b.get("type") == 1]
    last = max(ys + [r["rect"].y1 for r in p.get_drawings() if r["rect"].y1 < bottom_limit] or [0])
    fill = (last - 19 * 72 / 25.4) / (bottom_limit - 19 * 72 / 25.4)
    heads = []
    for b in blocks:
        for l in b.get("lines", []):
            sp = l["spans"]
            if sp and "SpaceGrotesk" in sp[0]["font"] and sp[0]["size"] > 11:
                t = "".join(s["text"] for s in sp).strip()
                if re.match(r"^\d", t):
                    heads.append(f"{t[:28]}@{(l['bbox'][1]) / H:.0%}")
    print(f"p{i + 1:02d} lleno {fill:4.0%}  " + "  ".join(heads))
