# FoodPal

A small self-hostable recipe app: keep ingredients with nutrition data, build recipes from them,
scale servings, and see calories and macros per serving. Rust, axum, SQLite, server-rendered HTML.

## Features

- Ingredients with nutrition per 100 g, filled in by hand or from a database lookup (see [Nutrition data](#nutrition-data)).
- Recipes with ingredient quantities in g, kg, ml, l, tsp, tbsp, cup or pieces, numbered steps, favorites and cloning.
- A file-manager style library: a black sidebar with All recipes, Favorites, Unfiled and your own folders (one level, with counts), a breadcrumb toolbar, and recipes as a list or as tiles.
  Create, rename and delete folders (deleting one moves its recipes to Unfiled), pick a folder in the recipe form, or use "Move to..." on a recipe. Search and the allergen filter work inside any folder.
- Ingredient picker in the recipe form: type to search, arrow keys and Enter to choose, or create a missing ingredient from the same box.
- Servings scaler: quantities and totals follow the number of servings; calories and macros are shown per serving.
- The 14 EU allergens: tick them per ingredient (or fill them from a barcode lookup). Recipes show the union of their ingredients' allergens, and the recipe list can hide recipes containing selected allergens.
- Settings page to enter your own USDA API key without touching files or restarting, and to choose the appearance:
  theme (system, light or dark), text size, row density, default recipe view and reduced motion. Appearance is stored in the database, so it applies to every browser that opens the app.
- Works on phones (the sidebar becomes a drawer) and without JavaScript for everything except the helpers (live filter, nutrition lookup, ingredient picker). No JavaScript framework, no fonts or other external assets.

## Install with Docker (recommended)

1. Get the code: `git clone <repo-url> && cd <dir>`
2. Optional: `cp .env.example .env` and put your USDA key in it (see [USDA API key](#usda-api-key); you can also do this later in the app).
3. Start it: `docker compose up -d --build`
4. Open <http://localhost:8080>.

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
docker run --init -d --name foodpal -p 8080:8080 -v foodpal-data:/data -e FOODPAL_USDA_KEY=your-key foodpal
```

(`-e FOODPAL_USDA_KEY=...` is optional.)

## Run without Docker

Install Rust with [rustup](https://rustup.rs/), then:

```sh
cp .env.example .env     # optional
cargo run --release      # http://localhost:8080
```

The database is the file `foodpal.db` in the current directory.

## USDA API key

The name lookup in the ingredient form uses [USDA FoodData Central](https://fdc.nal.usda.gov/). Without a key of your own FoodPal uses the
shared `DEMO_KEY`, which allows only about 30 lookups per hour, so it soon answers "Lookup limit reached".
A personal key is free: <https://fdc.nal.usda.gov/api-key-signup>.

Set it in any of these ways:

1. **Settings page** in the app (easiest): paste the key and save; it is stored in the database and applies at once.
2. **`.env` file** next to where you start the app (or next to `docker-compose.yml`): `FOODPAL_USDA_KEY=...`
3. **Environment variable** `FOODPAL_USDA_KEY`.

If several are set, the key saved in Settings wins, then the environment (a real environment variable beats `.env`), then `DEMO_KEY`.

There is no login: anyone who can open the app can change the settings, including the key. Do not expose it to the internet as is.

## Configuration

Set these as environment variables or in `.env` (see `.env.example`). All are optional.

| Variable           | Default        | Meaning                                                              |
|--------------------|----------------|----------------------------------------------------------------------|
| `FOODPAL_DB`       | `foodpal.db`   | Path of the SQLite database file (the Docker image uses `/data/foodpal.db`) |
| `FOODPAL_ADDR`     | `0.0.0.0:8080` | Address and port to listen on                                        |
| `FOODPAL_USDA_KEY` | `DEMO_KEY`     | USDA API key, see [above](#usda-api-key)                             |

With Docker Compose, `FOODPAL_DB` and `FOODPAL_ADDR` are fixed by `docker-compose.yml`; change the published port there instead.
Databases from earlier versions are upgraded automatically on start.

## Nutrition data

The ingredient form has a single "Find nutrition data" box; values are always editable by hand and nothing is stored except what you save.
Type what you are looking for and press Enter:

- **A name** searches [USDA FoodData Central](https://fdc.nal.usda.gov/) (Foundation and SR Legacy foods,
  public domain / CC0). Picking a result fills the nutrition fields, not the name.
- **A barcode** (8 to 14 digits) fetches the product from [Open Food Facts](https://world.openfoodfacts.org/)
  (data under the [ODbL](https://opendatacommons.org/licenses/odbl/1-0/)). It fills the nutrition fields and allergens, and the name if it is still empty.
  The barcode itself is not stored.

Volume units are converted to grams assuming water density, so calories for oil, flour, etc. are approximate;
ingredients counted in pieces are left out of the totals.

## Allergens

Allergen data is user-entered or comes from Open Food Facts and can be incomplete or wrong. Always check the product label.
Barcode lookup ticks both the allergens Open Food Facts lists as contained and its "may contain traces" ones, so it errs on the safe side.

## History

The previous Java version lives on branch `cesp-tudelft-team45` / tag `cesp-tudelft-team45-final`.

## License

Apache-2.0, see `LICENSE`.

### Third-party notices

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
