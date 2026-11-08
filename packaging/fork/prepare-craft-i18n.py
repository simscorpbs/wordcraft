#!/usr/bin/env python3
"""Build the craft-i18n tree this fork compiles with (CRAFT_I18N_DIR).

Upstream reads its interface catalogs and Language data from storytold/craft-i18n at the commit
in `craft-i18n.rev`. This fork keeps its own translations (the reviewed Brazilian Portuguese
catalog and the strings of its own features) in `packaging/fork/i18n-overlay/<locale>.tsv`.
This script exports craft-i18n at that commit into DEST and writes every overlay row into
`locales/<locale>/wordcraft.tsv`, replacing the row with the same context and English source.

    packaging/fork/prepare-craft-i18n.py ~/craft-i18n ~/craft-i18n-fork
    CRAFT_I18N_DIR=~/craft-i18n-fork CRAFT_I18N_REQUIRED=1 packaging/macos/package.sh ...
"""
import pathlib, shutil, subprocess, sys

def rows(path):
    out = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) != 3:
            continue
        out[(parts[0], parts[1])] = parts[2]
    return out

def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    repo = pathlib.Path(__file__).resolve().parents[2]
    src, dest = pathlib.Path(sys.argv[1]).expanduser(), pathlib.Path(sys.argv[2]).expanduser()
    rev = (repo / "craft-i18n.rev").read_text().strip()
    subprocess.run(["git", "-C", str(src), "fetch", "-q", "origin"], check=False)
    if dest.exists():
        shutil.rmtree(dest)
    dest.mkdir(parents=True)
    tar = subprocess.run(["git", "-C", str(src), "archive", rev], check=True, capture_output=True).stdout
    subprocess.run(["tar", "-x", "-C", str(dest)], input=tar, check=True)
    total = 0
    for ov in sorted((repo / "packaging/fork/i18n-overlay").glob("*.tsv")):
        loc = ov.stem
        cat = dest / "locales" / loc / "wordcraft.tsv"
        if not cat.exists():
            print(f"skip {loc}: no locales/{loc}/wordcraft.tsv in craft-i18n", file=sys.stderr)
            continue
        over = rows(ov)
        lines, seen = [], set()
        for line in cat.read_text(encoding="utf-8").splitlines():
            parts = line.split("\t")
            if line and not line.startswith("#") and len(parts) == 3 and (parts[0], parts[1]) in over:
                key = (parts[0], parts[1])
                lines.append("\t".join([*key, over[key]]))
                seen.add(key)
            else:
                lines.append(line)
        added = [k for k in over if k not in seen]
        if added:
            lines.append("")
            lines.append("# simscorpbs/wordcraft fork: packaging/fork/i18n-overlay/" + ov.name)
            lines.extend("\t".join([*k, over[k]]) for k in added)
        cat.write_text("\n".join(lines) + "\n", encoding="utf-8")
        total += len(over)
        print(f"{loc}: {len(over)} rows ({len(added)} new)")
    print(f"craft-i18n {rev[:8]} + {total} fork rows -> {dest}")

if __name__ == "__main__":
    main()
