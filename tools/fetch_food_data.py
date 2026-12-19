#!/usr/bin/env python3
"""Regenerate src/assets/foods.tsv from the Ciqual French food composition table (Anses), English names.

Usage: python3 tools/fetch_food_data.py   (then rebuild FoodPal)

Data: Anses, Ciqual French food composition table 2025, https://ciqual.anses.fr/.
It reads the public search endpoint that the Ciqual website itself uses: about 7 requests, one second apart.
That endpoint does not say which edition it serves, so the constants below name the edition this script was
checked against; if the food count differs, a newer edition may be out and the constants need updating.
"""
import datetime
import json
import re
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

URL = "https://ciqual.anses.fr/esearch/aliments/_search"
USER_AGENT = "FoodPal (self-hosted recipe app)"
OUT = Path(__file__).resolve().parent.parent / "src" / "assets" / "foods.tsv"
EDITION = "2025"
RELEASE_DATE = "2025-11-19"
EXPECTED_FOODS = 3484
PAGE = 500
PAUSE = 1.0  # seconds between requests
RETRIES = 3
TIMEOUT = 60

# Constituent names (English) in the order of the TSV columns kcal, protein, fat, carbs; all per 100 g.
CONSTITUENTS = [
    "Energy, Regulation EU No 1169/2011 (kcal/100g)",
    "Protein (g/100g)",
    "Fat (g/100g)",
    "Carbohydrate (g/100g)",
]
SOURCE_FIELDS = ["code", "nomEng", "nomFr", "groupeAfficheEng", "compos.constNomEng", "compos.compoTeneur"]
NUMBER = re.compile(r"\d+(,\d+)?")
BELOW = re.compile(r"<\s*\d+(,\d+)?")


def post(body):
    last = None
    for attempt in range(RETRIES + 1):
        if attempt:
            time.sleep(2 ** attempt)  # 2 s, 4 s, 8 s
        try:
            req = urllib.request.Request(
                URL,
                data=json.dumps(body).encode(),
                headers={"User-Agent": USER_AGENT, "Content-Type": "application/json", "Accept": "application/json"},
            )
            with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
                return json.load(r)
        except (urllib.error.URLError, TimeoutError, ValueError, OSError) as e:
            last = e
    raise RuntimeError(f"{URL}: {last}")


def fetch_all():
    """Every food as {code: _source}, and the number of foods the endpoint says it has."""
    foods = {}
    start, total = 0, None
    while total is None or start < total:
        if start:
            time.sleep(PAUSE)
        body = {"from": start, "size": PAGE, "query": {"match_all": {}}, "sort": ["_doc"], "_source": SOURCE_FIELDS}
        hits = post(body)["hits"]
        total = hits["total"]["value"] if isinstance(hits["total"], dict) else hits["total"]
        if not hits["hits"]:
            break
        for hit in hits["hits"]:
            foods[hit["_source"]["code"]] = hit["_source"]
        start += PAGE
        print(f"  {min(start, total)}/{total}", flush=True)
    return foods, total


def clean_name(s):
    return " ".join(str(s).replace("\t", " ").replace("\r", " ").replace("\n", " ").split())


def value(raw, food, constituent):
    """One composition value as TSV text, or None if unknown. Decimal comma; `traces` and `< x` are 0."""
    v = (raw or "").strip()
    if v in ("", "-"):
        return None
    if v == "traces" or BELOW.fullmatch(v):
        return "0"
    if NUMBER.fullmatch(v):
        return v.replace(",", ".")  # keeps the published precision
    sys.exit(f"error: food {food}: unexpected value {raw!r} for {constituent}")


def rows(foods):
    """TSV rows (name, kcal, protein, fat, carbs) sorted by name, and how many foods lack one of the four values."""
    out, skipped = [], 0
    for code, food in foods.items():
        name = clean_name(food.get("nomEng") or "")
        if not name:
            sys.exit(f"error: food {code} has no English name")
        by_name = {c["constNomEng"]: c.get("compoTeneur") for c in food.get("compos") or []}
        values = [value(by_name.get(c), code, c) for c in CONSTITUENTS]
        if None in values:
            skipped += 1  # unknown is not zero
        else:
            out.append((name, *values))
    out.sort(key=lambda r: (r[0].lower(), r[0]))
    return out, skipped


def main():
    print(f"fetching Ciqual {EDITION} ({EXPECTED_FOODS} foods expected) ...", flush=True)
    foods, total = fetch_all()
    if len(foods) != total or len(foods) != EXPECTED_FOODS:
        sys.exit(
            f"error: got {len(foods)} foods, the endpoint says {total}, this script expects {EXPECTED_FOODS}. "
            "A new Ciqual edition may be out: check it, then update EDITION, RELEASE_DATE and EXPECTED_FOODS. Nothing written."
        )
    table, skipped = rows(foods)
    header = (
        f"# Source: Anses, Ciqual French food composition table {EDITION}, https://ciqual.anses.fr/. "
        f"Data version {RELEASE_DATE}, retrieved {datetime.date.today().isoformat()}."
    )
    tmp = OUT.with_suffix(".tsv.tmp")
    tmp.write_text("\n".join([header, "name\tkcal\tprotein\tfat\tcarbs"] + ["\t".join(r) for r in table]) + "\n", encoding="utf-8")
    tmp.replace(OUT)
    print(f"wrote {len(table)} foods to {OUT}; skipped {skipped} without all four values")


if __name__ == "__main__":
    main()
