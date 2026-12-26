#!/usr/bin/env python3
"""Makes a sample statement (US-18): a PDF of the text in a .txt file, one
line of the text to one line of the page, so that the app reads the same
lines out of it as out of the statement the text was taken from.

The text is what the app read out of one of the owner's real statements,
with names, addresses, account numbers and amounts replaced; the real
statement never goes into the repo. A form feed starts a new page.

    scripts/sample-pdf.py testdata/statements/dnb-current.txt

writes testdata/statements/dnb-current.pdf. Needs nothing but Python.

With `--layout`, the text keeps the columns of the statement (US-23): it is
set in a font whose letters are all one width, so a letter's column in the
text is its place across the page, as the importer reads amounts by the
column they stand in.

    scripts/sample-pdf.py --layout testdata/statements/dnb-current.txt

A line written `@NN text` is set at line NN of its page, counted from 0,
though it comes first in the PDF's text: N26 writes the foot of each page
before its body (US-25). The lines after it go on where the others stopped.

A line written `% text` is no line of the page: it goes into the page's
content as a comment, where DAB's printing software writes them (US-85).
"""

import re
import sys
from pathlib import Path

# The characters beyond Latin-1 that the statements hold, at their place in
# WinAnsiEncoding, which the standard fonts use.
WIN_ANSI = {"€": 0x80, "•": 0x95, "–": 0x96, "—": 0x97, "’": 0x92, "„": 0x84, "“": 0x93, "”": 0x94}


def encoded(line: str) -> bytes:
    out = bytearray()
    for char in line:
        code = WIN_ANSI.get(char, ord(char))
        if code > 0xFF:
            sys.exit(f"{char!r} is not in WinAnsiEncoding")
        if char in "()\\":
            out += b"\\"
        out.append(code)
    return bytes(out)


PLACED = re.compile(r"@(\d+) (.*)")


def page_content(lines: list[str], layout: bool) -> bytes:
    size, leading, left = (6.5, 9, 20) if layout else (9, 11, 40)
    content = bytearray(f"BT /F1 {size} Tf\n".encode())
    next_line = 0
    for line in lines:
        if line.startswith("% "):
            content += b"\n" + encoded(line) + b"\n"
            continue
        placed = PLACED.fullmatch(line)
        if placed:
            at, line = int(placed[1]), placed[2]
        else:
            at, next_line = next_line, next_line + 1
        content += f"1 0 0 1 {left} {800 - at * leading} Tm ".encode()
        content += b"(" + encoded(line) + b") Tj\n"
    content += b"ET\n"
    return bytes(content)


def pdf(pages: list[list[str]], layout: bool = False) -> bytes:
    # Objects: 1 catalog, 2 pages, 3 font, then a page and its content each.
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        None,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /"
        + (b"Courier" if layout else b"Helvetica")
        + b" /Encoding /WinAnsiEncoding >>",
    ]
    kids = []
    for lines in pages:
        content = page_content(lines, layout)
        page_number = len(objects) + 1
        kids.append(f"{page_number} 0 R".encode())
        objects.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] "
            b"/Resources << /Font << /F1 3 0 R >> >> /Contents "
            + f"{page_number + 1} 0 R".encode()
            + b" >>"
        )
        objects.append(b"<< /Length " + str(len(content)).encode() + b" >>\nstream\n" + content + b"endstream")
    objects[1] = b"<< /Type /Pages /Kids [" + b" ".join(kids) + b"] /Count " + str(len(pages)).encode() + b" >>"

    out = bytearray(b"%PDF-1.4\n")
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n".encode() + body + b"\nendobj\n"
    xref = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    return bytes(out)


def main() -> None:
    names = sys.argv[1:]
    layout = "--layout" in names
    for name in [name for name in names if name != "--layout"]:
        source = Path(name)
        text = source.read_text(encoding="utf-8")
        pages = [page.strip("\n").split("\n") for page in text.split("\f")]
        source.with_suffix(".pdf").write_bytes(pdf(pages, layout))


if __name__ == "__main__":
    main()
