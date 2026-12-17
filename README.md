# FoodPal

A small self-hostable recipe app: keep ingredients with nutrition data, build recipes from them,
scale servings, and see calories and macros per serving. Rust, axum, SQLite, server-rendered HTML.

## Features

- Ingredients with nutrition per 100 g, filled in by hand or from a food database (see [Nutrition data](#nutrition-data)); name lookups work offline.
- Recipes with ingredient quantities in g, kg, ml, l, tsp, tbsp, cup or pieces, numbered step blocks (add, delete and drag to reorder, link ingredients to show their scaled amount), favorites and cloning.
- A file-manager style library: a black sidebar with All recipes, Favorites, Unfiled and your own folders (one level, with counts), a breadcrumb toolbar, and recipes as a list or as tiles.
  Create, rename and delete folders (deleting one moves its recipes to Unfiled), pick a folder in the recipe form, or use "Move to..." on a recipe. Search and the allergen filter work inside any folder.
- Ingredient picker in the recipe form: type to search, arrow keys and Enter to choose, or create a missing ingredient from the same box.
- Servings scaler: quantities and totals follow the number of servings; calories and macros are shown per serving.
- Recipe details: a photo (JPEG, PNG or WebP up to 5 MB, shown on the recipe and as a thumbnail in the library), a short description, prep and cook time, a source link and a note per ingredient ("chopped").
  Search finds recipes by title, description or ingredient name.
- Weight per piece: give an ingredient a weight for one piece (an egg is about 50 g) and recipes that count it in pieces are included in the nutrition totals. Ingredients without one are listed as "not counted".
- Shopping list: add a recipe's ingredients at the servings you are looking at, with amounts of the same ingredient added up (500 g and 1 kg make 1.5 kg), plus your own items.
  Tick items off while you shop (no page reload with JavaScript), copy the list as text or print it.
- Print: recipes and the shopping list have a print style: just the content, black on white, with the photo, ingredients at the current servings, steps, nutrition and allergens.
- Backup: download the whole database as one file from Settings.
- Optional password: set `FOODPAL_PASSWORD` to require a sign-in (see [Password](#password)).
- The 14 EU allergens: tick them per ingredient (or fill them from a barcode lookup). Recipes show the union of their ingredients' allergens, and the recipe list can hide recipes containing selected allergens.
- Settings page to choose the appearance: theme (system, light or dark), text size, row density, default recipe view and reduced motion.
  Appearance is stored in the database, so it applies to every browser that opens the app.
- Works on phones (the sidebar becomes a drawer) and without JavaScript for everything except the helpers (live filter, nutrition lookup, ingredient picker, styled dropdown lists). No JavaScript framework, no fonts or other external assets.

## Install with Docker (recommended)

1. Get the code: `git clone <repo-url> && cd <dir>`
2. Start it: `docker compose up -d --build`
3. Open <http://localhost:8080>.

Day to day:

```sh
git pull && docker compose up -d --build     # update
docker compose logs -f                       # logs
docker compose stop                          # stop (docker compose down removes the container too)
docker compose cp foodpal:/data/foodpal.db ./backup.db   # back up the database
```

Everything you create is stored in the Docker volume `foodpal-data`; it survives updates and `docker compose down`.

Without Compose:

```sh
docker build -t foodpal .
docker run --init -d --name foodpal -p 8080:8080 -v foodpal-data:/data foodpal
```

## Run without Docker

Install Rust with [rustup](https://rustup.rs/), then:

```sh
cp .env.example .env     # optional
cargo run --release      # http://localhost:8080
```

The database is the file `foodpal.db` in the current directory.

## Configuration

Set these as environment variables or in `.env` (see `.env.example`). All are optional.

| Variable       | Default        | Meaning                                                                     |
|----------------|----------------|-----------------------------------------------------------------------------|
| `FOODPAL_DB`   | `foodpal.db`   | Path of the SQLite database file (the Docker image uses `/data/foodpal.db`) |
| `FOODPAL_ADDR` | `0.0.0.0:8080` | Address and port to listen on                                               |
| `FOODPAL_PASSWORD` | _(unset)_  | Require this password to use the app; unset or empty means no login          |

With Docker Compose, `FOODPAL_DB` and `FOODPAL_ADDR` are fixed by `docker-compose.yml`; change the published port there instead.
Databases from earlier versions are upgraded automatically on start.

## Password

Without `FOODPAL_PASSWORD` there is no login: anyone who can open the app can change the settings and the data, so keep it on a trusted network.

With `FOODPAL_PASSWORD` set, every page except the sign-in page asks for the password first (the API answers 401). A successful sign-in sets a cookie that lasts 30 days;
"Sign out" appears at the bottom of the sidebar. A wrong password is slowed down by a second, which is all the protection against guessing there is, so choose a long one.
Sessions are kept in memory: restarting FoodPal signs everyone out.

The password and the cookie travel in clear text over plain HTTP. If the app is reachable from outside your home network, put an HTTPS reverse proxy (Caddy, nginx, Traefik) in front of it;
the cookie is then marked `Secure` when the proxy sends `X-Forwarded-Proto: https`.

## Backup and restore

Settings, Data, "Download backup" gives you `foodpal-backup-YYYY-MM-DD.db`: a consistent copy of everything (recipes, photos, ingredients, shopping list, settings) as one SQLite file. It is safe to take while the app is in use.
To restore, stop FoodPal, replace the database file (`FOODPAL_DB`, `foodpal.db` by default) with the backup, and start it again.
With Docker the file is `/data/foodpal.db` in the `foodpal-data` volume: `docker compose cp ./foodpal-backup-2026-12-17.db foodpal:/data/foodpal.db` while the container is stopped, or the other way round to back up from the command line.

## Nutrition data

The ingredient form has a single "Find nutrition data" box; values are always editable by hand and nothing is stored except what you save.

- **A name** is searched live in the food composition database of the [Swedish Food Agency (Livsmedelsverket)](https://www.livsmedelsverket.se/en/about-us/open-data/food-composition-data/):
  about 2,600 foods with English names, calories, protein, fat and carbs per 100 g. The data is licensed
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); the Swedish Food Agency must be stated as the source (FoodPal does so in Settings and below).
  It is bundled in the app (`src/assets/foods.tsv`), so name lookups work offline and no data leaves your server. Picking a result fills the nutrition fields, not the name.
- **A barcode** (8 to 14 digits, press Enter) fetches the product from [Open Food Facts](https://world.openfoodfacts.org/)
  (data under the [ODbL](https://opendatacommons.org/licenses/odbl/1-0/)); this is the only lookup that goes online. It fills the nutrition fields and allergens, and the name if it is still empty.
  The barcode itself is not stored.

To refresh the bundled data (takes about 10 minutes, it is polite to the API and needs Python 3 and internet), then rebuild:

```sh
python3 tools/fetch_food_data.py
cargo build --release     # or: docker compose up -d --build
```

Volume units are converted to grams assuming water density, so calories for oil, flour, etc. are approximate.
Ingredients counted in pieces use the ingredient's "Weight of one piece"; without one they are left out of the totals and named under the nutrition figures.

## Allergens

Allergen data is user-entered or comes from Open Food Facts and can be incomplete or wrong. Always check the product label.
Barcode lookup ticks both the allergens Open Food Facts lists as contained and its "may contain traces" ones, so it errs on the safe side.

## History

The previous Java version lives on branch `cesp-tudelft-team45` / tag `cesp-tudelft-team45-final`.

## License

Apache-2.0, see `LICENSE`.

### Third-party notices

Food composition data: [Livsmedelsverket (Swedish Food Agency)](https://www.livsmedelsverket.se/en/about-us/open-data/food-composition-data/),
Food Composition Database, licensed [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The bundled copy in `src/assets/foods.tsv` is a reduced extract
(name, calories, protein, fat and carbs per 100 g) made with `tools/fetch_food_data.py`; its first line names the data version.
Barcode data comes from [Open Food Facts](https://world.openfoodfacts.org/) under the [ODbL](https://opendatacommons.org/licenses/odbl/1-0/).

The icons in the interface (`src/assets/sprite.svg`) are taken from [Lucide](https://lucide.dev/) and used under the ISC License:

```
ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part of Feather (MIT).
All other copyright (c) for Lucide are held by Lucide Contributors 2022.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```
