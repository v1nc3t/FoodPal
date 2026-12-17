#!/usr/bin/env python3
"""Regenerate src/assets/foods.tsv from the Swedish Food Agency (Livsmedelsverket) food composition database.

Usage: python3 tools/fetch_food_data.py   (then rebuild FoodPal)

Data: Livsmedelsverket, Food Composition Database, CC BY 4.0 (the Swedish Food Agency must be stated as the source).
https://www.livsmedelsverket.se/en/about-us/open-data/food-composition-data/
Takes about 10 minutes: one request per food, at most ~5 requests per second.
"""
import datetime
import json
import sys
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BASE = "https://dataportal.livsmedelsverket.se/livsmedel/api/v1/livsmedel"
USER_AGENT = "FoodPal/0.1 (self-hosted recipe app)"
OUT = Path(__file__).resolve().parent.parent / "src" / "assets" / "foods.tsv"
REQUESTS_PER_SECOND = 5
RETRIES = 3
TIMEOUT = 30
MAX_FAILED = 0.01  # abort if more than 1% of the foods fail

_lock = threading.Lock()
_next_slot = 0.0


def _throttle():
    """Hand out request slots 1/REQUESTS_PER_SECOND apart, across all threads."""
    global _next_slot
    with _lock:
        now = time.monotonic()
        slot = max(now, _next_slot)
        _next_slot = slot + 1.0 / REQUESTS_PER_SECOND
    time.sleep(max(0.0, slot - now))


def get_json(url):
    last = None
    for attempt in range(RETRIES + 1):
        if attempt:
            time.sleep(2 ** attempt)  # 2 s, 4 s, 8 s
        _throttle()
        try:
            req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
            with urllib.request.urlopen(req, timeout=TIMEOUT) as r:
                return json.load(r)
        except (urllib.error.URLError, TimeoutError, ValueError, OSError) as e:
            last = e
    raise RuntimeError(f"{url}: {last}")


def clean_name(s):
    return " ".join(str(s).replace("\t", " ").replace("\r", " ").replace("\n", " ").split())


def nutrients(rows):
    """kcal, protein, fat, carbs per 100 g from one /naringsvarden response (kcal is None if missing)."""
    out = {"kcal": None, "protein": 0.0, "fat": 0.0, "carbs": 0.0}
    keys = {"PROT": "protein", "FAT": "fat", "CHO": "carbs"}
    for row in rows:
        code, unit, value = row.get("euroFIRkod"), row.get("enhet"), row.get("varde")
        if not isinstance(value, (int, float)):
            continue
        grams = row.get("viktGram")
        if isinstance(grams, (int, float)) and grams > 0 and grams != 100:
            value = value * 100.0 / grams
        if code == "ENERC" and unit == "kcal":
            out["kcal"] = value
        elif code in keys:
            out[keys[code]] = value
    return out


def main():
    foods = get_json(f"{BASE}?offset=0&limit=3000&sprak=2")
    listed = foods["livsmedel"]
    total = foods.get("_meta", {}).get("totalRecords", len(listed))
    if total != len(listed):
        sys.exit(f"error: the list has {len(listed)} foods but the API says {total}; raise the limit")
    print(f"{len(listed)} foods; fetching nutrients at ~{REQUESTS_PER_SECOND} requests/s ...", flush=True)

    done = [0]
    failed = []

    def fetch(food):
        number = food["nummer"]
        try:
            rows = get_json(f"{BASE}/{number}/naringsvarden?sprak=2")
        except RuntimeError as e:
            failed.append((number, str(e)))
            rows = None
        done[0] += 1
        if done[0] % 200 == 0:
            print(f"  {done[0]}/{len(listed)}", flush=True)
        return food, rows

    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(fetch, listed))

    if len(failed) > MAX_FAILED * len(listed):
        for number, err in failed[:10]:
            print(f"  failed {number}: {err}", file=sys.stderr)
        sys.exit(f"error: {len(failed)} of {len(listed)} foods failed (more than 1%); nothing written")

    lines = []
    for food, rows in results:
        if rows is None:
            continue
        n = nutrients(rows)
        name = clean_name(food.get("namn", ""))
        if n["kcal"] is None or not name:
            continue
        lines.append((name, f"{int(n['kcal'] + 0.5)}", f"{n['protein']:.1f}", f"{n['fat']:.1f}", f"{n['carbs']:.1f}"))
    lines.sort(key=lambda l: (l[0].lower(), l[0]))

    version = max(f["version"] for f in listed if f.get("version"))[:10]
    today = datetime.date.today().isoformat()
    header = (
        "# Source: Livsmedelsverket (Swedish Food Agency), Food Composition Database, CC BY 4.0. "
        f"Data version {version}, fetched {today}."
    )
    tmp = OUT.with_suffix(".tsv.tmp")
    tmp.write_text("\n".join([header, "name\tkcal\tprotein\tfat\tcarbs"] + ["\t".join(l) for l in lines]) + "\n", encoding="utf-8")
    tmp.replace(OUT)
    print(f"wrote {len(lines)} foods to {OUT} (data version {version}); {len(failed)} failed, {len(listed) - len(failed) - len(lines)} without kcal skipped")


if __name__ == "__main__":
    main()
