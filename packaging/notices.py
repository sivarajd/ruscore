#!/usr/bin/env python3
"""Write the licenses of everything RuScore contains: packaging/notices.py OUTPUT.html

Needs cargo-about 0.9.3: cargo install cargo-about --version 0.9.3 --locked --features cli

Each license text appears once, under the packages that use it. Their copies differ mostly in the
copyright line, which is listed with the package.
"""

import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "crates/ruscore-ui/assets/fonts/Leland-LICENSE.txt"
SOUNDS = ROOT / "crates/orchestrion/data/MuseScore_General-LICENSE.txt"

COPYRIGHT = re.compile(r"^(copyright\b|\(c\)|©|portions copyright\b).*(\d{4}|\(c\)|©|by |author|contributor|developer)", re.I)
# The gaps in a license text that its user was meant to fill in.
PLACEHOLDER = re.compile(r"[<\[{](year|yyyy|copyright holders?|name of copyright owner|owner|fullname)", re.I)
TITLE = re.compile(r"^(the )?mit license( \(mit\))?$", re.I)
APACHE_END = "END OF TERMS AND CONDITIONS"

HEAD = """<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Third-party licenses in RuScore</title>
<style>
body { font: 16px/1.5 system-ui, sans-serif; max-width: 50rem; margin: 2rem auto; padding: 0 1rem; }
pre { white-space: pre-wrap; background: #f3f4f6; color: #111; padding: 1rem; }
</style>
<h1>Third-party licenses in RuScore</h1>
<p>RuScore itself is under the GNU General Public License, version 3. It contains the work below,
under the licenses shown. Each text applies to every package listed above it. Beside a package are
its copyright lines, or its authors if its license names no holder. "source" leads to the source
code of each. RuScore uses them unchanged, except for acorde-render-svg, whose changed copy is in
<a href="https://github.com/sivarajd/ruscore/tree/main/vendor/acorde-render-svg">RuScore's own source</a>.</p>
"""


def run(*command):
    return json.loads(subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE).stdout)


def section(title, body):
    return f"<h2>{html.escape(title)}</h2>\n{body}\n"


def pre(text):
    return f"<pre>{html.escape(text.strip())}</pre>"


def split(text):
    """The copyright lines of a license text, and the rest of it."""
    # Some copies are the comment at the top of a source file.
    text = "\n".join(re.sub(r"^\s*//\s?", "", line) for line in text.splitlines())
    holders, rest = [], []
    for line in text.splitlines():
        words = " ".join(line.split())
        if PLACEHOLDER.search(words) and "copyright" in words.lower():
            continue
        if COPYRIGHT.match(words):
            holders.append(words)
        elif not TITLE.match(words):
            rest.append(line)
    return holders, re.sub(r"\n{3,}", "\n\n", "\n".join(rest)).strip("\n")


def comparable(text):
    """Equal for two copies that say the same."""
    terms, end, appendix = text.partition(APACHE_END)
    # How to apply the Apache license is advice and not a part of it.
    if end and "apply the Apache License to your work" in appendix:
        limit = "limitations under the License."
        text = terms + end + appendix.partition(limit)[2]
    text = text.replace("http://", "https://").translate(str.maketrans("“”‘’", "\"\"''"))
    return " ".join(text.split()).lower()


def package(crate, holders):
    name, version = html.escape(crate["name"]), html.escape(crate["version"])
    source = f"https://crates.io/crates/{name}/{version}"
    home = html.escape(crate.get("repository") or source)
    credit = "; ".join(holders) or ", ".join(crate.get("authors") or [])
    credit = f"<br>{html.escape(credit)}" if credit else ""
    return f'<li><a href="{home}">{name}</a> {version} (<a href="{source}">source</a>){credit}</li>'


def main(out):
    page = [HEAD, section("Leland and Leland Text fonts", pre(FONTS.read_text("utf-8")))]
    page.append(section("Built-in instrument sounds", "<p>Measured from MuseScore General.</p>\n" + pre(SOUNDS.read_text("utf-8"))))
    # The interface fonts are inside a crate, each with a license file of its own.
    crates = run("cargo", "metadata", "--locked", "--format-version", "1")["packages"]
    manifest = next(c["manifest_path"] for c in crates if c["name"] == "epaint_default_fonts")
    for file in sorted(Path(manifest).parent.glob("fonts/*.txt")):
        page.append(section(f"Interface fonts: {file.stem}", pre(file.read_text("utf-8"))))
    page.append(section("Rust standard library", """<p>Copyright (c) The Rust Project Contributors. Used
under the MIT License or the Apache License 2.0, both below.
<a href="https://github.com/rust-lang/rust">Source</a></p>"""))

    about = run("cargo", "about", "generate", "--locked", "--fail", "--format", "json",
                "-c", "packaging/about.toml", "--manifest-path", "crates/ruscore/Cargo.toml")
    groups = {}
    for license in about["licenses"]:
        holders, text = split(license["text"])
        group = groups.setdefault((license["name"], comparable(text)), {"text": text, "users": {}})
        # The longest copy is the complete one.
        group["text"] = max(group["text"], text, key=len)
        for user in license["used_by"]:
            crate = user["crate"]
            entry = group["users"].setdefault((crate["name"], crate["version"]), (crate, []))
            entry[1].extend(h for h in holders if h not in entry[1])
    order = sorted(groups.items(), key=lambda item: (item[0][0], -len(item[1]["users"])))
    for (name, _), group in order:
        users = "\n".join(package(*group["users"][key]) for key in sorted(group["users"]))
        page.append(section(name, f"<ul>\n{users}\n</ul>\n{pre(group['text'])}"))
    page.append("</html>\n")
    Path(out).write_text("".join(page), "utf-8", newline="\n")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
