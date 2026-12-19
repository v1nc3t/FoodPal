# FoodPal

A small recipe app you host yourself. Keep your ingredients, build recipes from them, scale the servings,
and see the calories, protein, fat and carbs of every recipe, per serving and in total.

One Rust binary and one SQLite file. No account, no tracking, no JavaScript framework.

![A recipe in FoodPal](docs/recipe.png)

<details>
<summary>More screenshots</summary>

![The recipe editor](docs/editor.png)

</details>

## Features

**Recipes**
- Step blocks you can add, delete and drag into order. Link an ingredient in a step and it shows the right amount for the servings on screen.
- Change the servings and every quantity and total follows.
- Photo, description, prep and cook time, source link, and a note per ingredient.
- Folders, favorites, cloning, printing, and search by title, description or ingredient.

**Nutrition and allergens**
- Calories, protein, fat and carbs for each recipe, per serving and in total.
- Look up foods by name in the French [Ciqual](https://ciqual.anses.fr/) table. It is built in and works offline.
- Look up packaged products by barcode with [Open Food Facts](https://world.openfoodfacts.org/).
- The 14 EU allergens per ingredient, summed up per recipe, with a filter to hide recipes.

**Everyday use**
- Shopping list that adds up the same ingredient across recipes.
- Light and dark theme, text size, density, and a layout for phones.
- One-click backup and an optional password.

## Install

### Docker (recommended)

You need [Docker](https://docs.docker.com/get-docker/) with Compose.

```sh
git clone https://github.com/v1nc3t/FoodPal.git
cd FoodPal
docker compose up -d --build
```

Open <http://localhost:8080>. FoodPal starts again by itself after a crash or a reboot.

**Port 8080 already taken?** Put another one in a file named `.env` next to `docker-compose.yml`, then run the last command again:

```sh
FOODPAL_PORT=8090
```

| To do this      | Run                                           |
|-----------------|-----------------------------------------------|
| Update          | `git pull && docker compose up -d --build`    |
| See the logs    | `docker compose logs -f`                      |
| Stop            | `docker compose down`                         |

### Without Docker

Install Rust with [rustup](https://rustup.rs/) and a C compiler (`build-essential` on Debian and Ubuntu), then:

```sh
git clone https://github.com/v1nc3t/FoodPal.git
cd FoodPal
cargo build --release
./target/release/foodpal
```

Open <http://localhost:8080>. FoodPal runs until you close the terminal.

## Where your data is

Everything is in one file, and restarting or updating FoodPal does not touch it.

| Install        | Database file                                              |
|----------------|------------------------------------------------------------|
| Docker         | `data/foodpal.db`, next to `docker-compose.yml`            |
| Without Docker | `~/.local/share/foodpal/foodpal.db`, wherever you start it |

FoodPal prints the full path when it starts.

**Coming from an older version?**
- Without Docker, the database used to be `foodpal.db` in the folder you started from. Start FoodPal once from that folder and it copies the file to the new place. The old file stays as it was.
- With Docker, the data used to be in a volume named `foodpal-data`. Copy it over once, before you start the new version:

  ```sh
  docker compose down
  docker run --rm -v foodpal-data:/from -v "$PWD/data":/to debian:bookworm-slim cp -an /from/. /to/
  ```

### Back up and restore

**Back up:** Settings, then "Download backup". You get one file with everything in it: recipes, photos, ingredients, shopping list and settings. It is safe to do while you use the app.

**Restore** replaces everything in FoodPal with the backup. With Docker:

```sh
docker compose stop
docker compose cp ./foodpal-backup-2026-12-19.db foodpal:/data/foodpal.db
docker compose start
```

Without Docker: stop FoodPal, replace the database file with your backup (keep the name `foodpal.db`), and start it again.

## Configuration

All optional. Set them as environment variables or in a `.env` file (see [`.env.example`](.env.example)).

| Variable           | Default                             | Meaning                                                            |
|--------------------|-------------------------------------|--------------------------------------------------------------------|
| `FOODPAL_PASSWORD` | _(none)_                            | Ask for this password before showing anything                      |
| `FOODPAL_PORT`     | `8080`                              | Docker only: the port on your machine                              |
| `FOODPAL_ADDR`     | `0.0.0.0:8080`                      | Without Docker: the address and port to listen on                  |
| `FOODPAL_DB`       | `~/.local/share/foodpal/foodpal.db` | Without Docker: the database file                                  |

### Before you open it to the internet

- Without `FOODPAL_PASSWORD`, anyone who can reach the app can read and change everything. Keep it on a network you trust, or set a long password.
- Passwords travel in clear text over plain HTTP. Put an HTTPS reverse proxy such as Caddy, nginx or Traefik in front, and have it send `X-Forwarded-Proto: https`.
- Restarting FoodPal signs everyone out. Your recipes are not affected.

## About the numbers

- Foods by name come from the Ciqual 2025 table by ANSES, the French food safety agency. Foods with a missing value for calories, protein, fat or carbs are left out, and "traces" or "less than" values count as 0.
- Spoons, cups and millilitres are converted as if everything weighed the same as water, so oil or flour measured that way is approximate. Use grams when it matters.
- Ingredients counted in pieces need a "Weight of one piece". Without it they are left out of the totals, and the recipe says so.
- **Allergens can be incomplete or wrong.** They are typed in by you or come from Open Food Facts. Always check the label.

A barcode lookup is the only thing that contacts another server. It sends just the barcode to Open Food Facts.

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
python3 tools/fetch_food_data.py     # refresh the Ciqual data, then rebuild
```

Built with [axum](https://github.com/tokio-rs/axum), [maud](https://maud.lambda.xyz/) and [rusqlite](https://github.com/rusqlite/rusqlite).

FoodPal began as a Java team project at TU Delft. That version is kept on the branch
[`cesp-tudelft-team45`](https://github.com/v1nc3t/FoodPal/tree/cesp-tudelft-team45), under its own Apache-2.0 license.

## License

Copyright (C) 2026 v1nc3t

FoodPal is free software under the [GNU General Public License, version 3](LICENSE). You may use, change and share it.
If you share it, changed or not, you must pass on the source code under the same license. It comes with no warranty.

### Third-party material

- **Food data:** Anses. 2025. Ciqual French food composition table. <https://ciqual.anses.fr/>. `src/assets/foods.tsv` is an extract with the name,
  calories, protein, fat and carbs per 100 g; its first line has the release and retrieval dates. ANSES does not endorse FoodPal.
- **Barcode data:** [Open Food Facts](https://world.openfoodfacts.org/), under the [ODbL](https://opendatacommons.org/licenses/odbl/1-0/).
- **Icons:** [Lucide](https://lucide.dev/), under the ISC License:

<details>
<summary>ISC License text</summary>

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

</details>
