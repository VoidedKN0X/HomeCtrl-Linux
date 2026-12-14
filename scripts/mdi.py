#!/usr/bin/env python3
"""Builds data/mdi.tsv (icon name, SVG path) from @mdi/js's mdi.js for the Material Design Icons
Home Assistant uses by default (Pictogrammers, Apache-2.0).

    python3 -I scripts/mdi.py <mdi.js> <@mdi/svg meta.json> <names file> [...] > data/mdi.tsv
Names files hold "mdi:x", "x" or "mdiX" names, any text around them: Home Assistant Core's
homeassistant/components/*/icons.json of the entity domains, the frontend's src/data/icons.ts,
src/common/entity/*, the Overview strategies, sidebar and more-info controls, and
data/mdi-extra.txt (the drawer's, the top bar's and common area icons)."""
import re, sys

def kebab(camel):
    s = camel[3:]
    s = re.sub(r'(?<=[a-z0-9])([A-Z])', r'-\1', s)
    s = re.sub(r'(?<=[A-Za-z])([0-9])', r'-\1', s)
    return s.lower()

import json
# The exact names: "molecule-co2" is mdiMoleculeCo2, "battery-50" is mdiBattery50.
names = {"mdi" + "".join(p.capitalize() for p in x["name"].split("-")): x["name"] for x in json.load(open(sys.argv[2]))}
paths = {}
for m in re.finditer(r'export var (mdi[A-Za-z0-9]+) = "([^"]+)"', open(sys.argv[1]).read()):
    paths[names.get(m.group(1), kebab(m.group(1)))] = m.group(2)
camel = {v: k for k, v in names.items()}
want = set()
for f in sys.argv[3:]:
    txt = open(f).read()
    want.update(re.findall(r'mdi:([a-z0-9-]+)', txt))
    want.update(names.get(x, kebab(x)) for x in re.findall(r'\b(mdi[A-Z][A-Za-z0-9]+)\b', txt))
    want.update(re.findall(r'^([a-z0-9-]+)$', txt, re.M))
missing = sorted(w for w in want if w not in paths)
if missing:
    print("not in mdi.js:", " ".join(missing[:40]), file=sys.stderr)
for name in sorted(w for w in want if w in paths):
    print(f"{name}\t{paths[name]}")
