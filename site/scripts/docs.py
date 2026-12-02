#!/usr/bin/env python3
"""Renders ../../docs.md into public/docs/index.html (served at /docs). Handles only what docs.md uses."""
import html
import re
from pathlib import Path

SITE = Path(__file__).resolve().parents[1]
SRC = SITE.parent / "docs.md"
OUT = SITE / "public" / "docs" / "index.html"


def inline(text: str) -> str:
    parts = re.split(r"(`[^`]+`)", text)
    out = []
    for p in parts:
        if p.startswith("`") and p.endswith("`") and len(p) > 1:
            out.append(f"<code>{html.escape(p[1:-1])}</code>")
            continue
        p = html.escape(p, quote=False)
        p = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", p)
        p = re.sub(r"\[([^\]]+)\]\(([^)]+)\)", r'<a href="\2">\1</a>', p)
        out.append(p)
    return "".join(out)


def cells(line: str) -> list[str]:
    return [c.strip() for c in line.strip().strip("|").split("|")]


def render(md: str) -> str:
    lines = md.splitlines()
    out, i = [], 0
    while i < len(lines):
        line = lines[i]
        if line.startswith("```"):
            i += 1
            code = []
            while not lines[i].startswith("```"):
                code.append(lines[i])
                i += 1
            out.append(f"<pre><code>{html.escape(chr(10).join(code))}</code></pre>")
        elif m := re.match(r"(#+) (.*)", line):
            n = len(m[1])
            slug = re.sub(r"[^a-z0-9]+", "-", m[2].lower()).strip("-")
            out.append(f'<h{n} id="{slug}">{inline(m[2])}</h{n}>')
        elif line.startswith("|"):
            head = cells(line)
            i += 2
            rows = []
            while i < len(lines) and lines[i].startswith("|"):
                rows.append(cells(lines[i]))
                i += 1
            th = "".join(f"<th>{inline(c)}</th>" for c in head)
            tb = "".join("<tr>" + "".join(f"<td>{inline(c)}</td>" for c in r) + "</tr>" for r in rows)
            out.append(f"<div class=\"tbl\"><table><thead><tr>{th}</tr></thead><tbody>{tb}</tbody></table></div>")
            continue
        elif re.match(r"(- |\d+\. )", line):
            tag = "ul" if line.startswith("- ") else "ol"
            items = []
            while i < len(lines) and re.match(r"(- |\d+\. )", lines[i]):
                items.append(re.sub(r"^(- |\d+\. )", "", lines[i]))
                i += 1
            out.append(f"<{tag}>" + "".join(f"<li>{inline(x)}</li>" for x in items) + f"</{tag}>")
            continue
        elif line.strip():
            para = [line]
            while i + 1 < len(lines) and lines[i + 1].strip() and not re.match(r"(#|```|\||- |\d+\. )", lines[i + 1]):
                i += 1
                para.append(lines[i])
            out.append(f"<p>{inline(' '.join(para))}</p>")
        i += 1
    return "\n".join(out)


PAGE = """<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>thanos docs</title>
    <meta name="description" content="Every thanos command, how it decides what's idle, Full Disk Access, and files." />
    <link rel="canonical" href="https://thanos.anubhav.wtf/docs" />
    <meta name="color-scheme" content="dark light" />
    <link rel="icon" href="/icon.svg" type="image/svg+xml" />
    <link rel="icon" href="/icon32.png" type="image/png" sizes="32x32" />
    <style>
      :root {
        color-scheme: dark light;
        --bg: #0d1117; --sunk: #010409; --line: #30363d; --ink: #e6edf3; --muted: #9aa4b0; --accent: #a855f7;
        --mono: ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, monospace;
        --sans: -apple-system, BlinkMacSystemFont, "Segoe UI", Helvetica, Arial, sans-serif;
      }
      @media (prefers-color-scheme: light) {
        :root { --bg: #fff; --sunk: #f6f8fa; --line: #d1d9e0; --ink: #1f2328; --muted: #59636e; --accent: #8250df; }
      }
      * { box-sizing: border-box; }
      body { margin: 0; background: var(--bg); color: var(--ink); font: 15px/1.65 var(--sans); -webkit-font-smoothing: antialiased; }
      main { width: min(760px, calc(100% - 32px)); margin: 0 auto; padding: 32px 0 80px; }
      .top { display: flex; gap: 16px; align-items: baseline; margin-bottom: 24px; font: 13px var(--mono); }
      .top a { color: var(--muted); text-decoration: none; }
      .top a:hover { color: var(--ink); }
      h1 { font: 600 26px/1.3 var(--mono); margin: 0 0 8px; }
      h2 { font: 600 18px/1.3 var(--mono); margin: 40px 0 12px; padding-top: 16px; border-top: 1px solid var(--line); }
      h3 { font: 600 15px/1.3 var(--mono); margin: 24px 0 8px; }
      p, li { color: var(--muted); }
      strong { color: var(--ink); }
      a { color: var(--accent); }
      code { font: 13px var(--mono); color: var(--ink); background: var(--sunk); border: 1px solid var(--line); border-radius: 4px; padding: 1px 5px; }
      pre { background: var(--sunk); border: 1px solid var(--line); border-radius: 8px; padding: 12px 14px; overflow-x: auto; }
      pre code { border: 0; padding: 0; background: none; font-size: 12.5px; line-height: 1.6; }
      .tbl { overflow-x: auto; }
      table { border-collapse: collapse; width: 100%; font-size: 14px; }
      th, td { text-align: left; vertical-align: top; padding: 8px 10px; border-bottom: 1px solid var(--line); }
      th { color: var(--ink); font-weight: 600; }
      td { color: var(--muted); }
      td code { white-space: nowrap; }
    </style>
  </head>
  <body>
    <main>
      <nav class="top"><a href="/">← thanos</a><a href="https://github.com/anubhavitis/thanos">GitHub</a></nav>
BODY
    </main>
  </body>
</html>
"""


def main() -> None:
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text(PAGE.replace("BODY", render(SRC.read_text())))
    print(OUT)


if __name__ == "__main__":
    main()
