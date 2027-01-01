# FoodPal

A small recipe app you host yourself. Keep your ingredients, build recipes from them, scale the servings,
and see the calories, protein, fat and carbs of every recipe, per serving and in total.

One Rust binary and one SQLite file. No cloud, no tracking, no JavaScript framework.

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
- An account for each person you share it with, and one-click backup.

## Install

### Docker (recommended)

You need [Docker](https://docs.docker.com/get-docker/) with Compose. The image `ghcr.io/v1nc3t/foodpal` runs on x86_64
and on 64-bit ARM, such as a Raspberry Pi with a 64-bit system.

```sh
mkdir foodpal && cd foodpal
curl -fsSLO https://raw.githubusercontent.com/v1nc3t/FoodPal/main/docker-compose.yml
docker compose up -d
```

Open <http://localhost:8080>. The first time, FoodPal asks for a setup code: run `docker compose logs foodpal` to see it,
then create your account (see [Accounts](#accounts)). FoodPal starts again by itself after a crash or a reboot.

**Port 8080 already taken?** Put another one in a file named `.env` next to `docker-compose.yml`, then run the last command again:

```sh
FOODPAL_PORT=8090
```

| To do this      | Run                                              |
|-----------------|--------------------------------------------------|
| Update          | `docker compose pull && docker compose up -d`    |
| See the logs    | `docker compose logs -f`                         |
| Stop            | `docker compose down`                            |

The tag `1` in `docker-compose.yml` follows every 1.x release. To update only when you choose, put an exact version
there instead, such as `ghcr.io/v1nc3t/foodpal:1.2.0` (see [Releases](https://github.com/v1nc3t/FoodPal/releases)).

**Without Compose:**

```sh
docker run -d --name foodpal --restart unless-stopped -p 8080:8080 -v "$PWD/data:/data" ghcr.io/v1nc3t/foodpal:1
```

**Build the image yourself:** clone this repository and run `docker compose up -d --build` in it. Update with
`git pull && docker compose up -d --build`.

### Without Docker

**Ready-made binary:** download the file for your machine (x86_64 or aarch64 Linux) from
[Releases](https://github.com/v1nc3t/FoodPal/releases), then:

```sh
tar xzf foodpal-v1.2.0-x86_64-linux.tar.gz
./foodpal-v1.2.0-x86_64-linux/foodpal
```

**From source:** install Rust with [rustup](https://rustup.rs/) and a C compiler (`build-essential` on Debian and Ubuntu), then:

```sh
git clone https://github.com/v1nc3t/FoodPal.git
cd FoodPal
cargo build --release
./target/release/foodpal
```

Open <http://localhost:8080> and create your account with the setup code that FoodPal printed in the terminal
(see [Accounts](#accounts)). FoodPal runs until you close the terminal.

## Accounts

Everyone signs in with their own username and password. All accounts share the same recipes, folders, ingredients
and shopping list. The look (theme, text size and so on) is saved per person.

**First start.** FoodPal prints a one-time setup code in its log:

```text
No accounts yet. Open FoodPal in your browser and enter this setup code to create the admin account: ABCD-EFGH-JKLM
```

With Docker, see it with `docker compose logs foodpal`. Open FoodPal, enter the code and choose a username and a
password. That first account is an admin. Without the code nobody can create it, so it is safe to start FoodPal on a
shared network.

**Add someone.** Settings, then People: type a username and a password and give both to them. They can change the
password under Settings, then Account. Switch on "Admin" only for people who may also add and remove others and
download backups.

**Forgot a password?** The sign-in page has a "Forgot password?" button that explains these steps. An admin can set
a new one under Settings, then People. If you are the only admin and forgot
yours, run this on the server. It prints a new password and signs that account out everywhere:

```sh
docker compose exec -u foodpal foodpal foodpal reset-password yourname   # with Docker
./target/release/foodpal reset-password yourname                         # without Docker
```

## Where your data is

Everything is in one file, and restarting or updating FoodPal does not touch it.

| Install        | Database file                                              |
|----------------|------------------------------------------------------------|
| Docker         | `data/foodpal.db`, next to `docker-compose.yml`            |
| Without Docker | `~/.local/share/foodpal/foodpal.db`, wherever you start it |

FoodPal prints the full path when it starts. The file holds the password hashes, so only its owner can read it. With
Docker that owner is the container's user (uid 10001); use "Download backup" rather than copying the file.

**Coming from an older version?**
- Without Docker, the database used to be `foodpal.db` in the folder you started from. Start FoodPal once from that folder and it copies the file to the new place. The old file stays as it was.
- With Docker, the data used to be in a volume named `foodpal-data`. Copy it over once, before you start the new version:

  ```sh
  docker compose down
  docker run --rm -v foodpal-data:/from -v "$PWD/data":/to debian:bookworm-slim cp -an /from/. /to/
  ```

### Back up and restore

**Back up:** Settings, then "Download backup" (admins only). You get one file with everything in it: recipes, photos,
ingredients, shopping list, settings and accounts. Keep it private: it holds the password hashes. It is safe to do
while you use the app.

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
| `FOODPAL_PORT`     | `8080`                              | Docker only: the port on your machine                              |
| `FOODPAL_ADDR`     | `0.0.0.0:8080`                      | Without Docker: the address and port to listen on                  |
| `FOODPAL_DB`       | `~/.local/share/foodpal/foodpal.db` | Without Docker: the database file                                  |
| `FOODPAL_TRUSTED_PROXIES` | none                         | Behind a reverse proxy: its address, for example `172.18.0.5`. See below. |

### Sharing it with someone outside your home

- The easiest safe way is a private network such as [Tailscale](https://tailscale.com/) or WireGuard. Your friend
  joins it and opens FoodPal on its private address, and nothing is open to the internet.
- If you open a port instead, put an HTTPS reverse proxy such as Caddy, nginx or Traefik in front, and have it send
  `X-Forwarded-Proto: https`. Over plain HTTP, passwords and sessions travel in clear text. With the proxy on the same
  machine, publish FoodPal on localhost only: `ports: ["127.0.0.1:${FOODPAL_PORT:-8080}:8080"]` in `docker-compose.yml`.
- Sign-in attempts are limited per 15 minutes: 5 per username from one address, 50 per username in all, and 20 per
  address. People who are already signed in are not affected.
- Behind a proxy every visitor has the proxy's address, so those 20 are shared, unless you set
  `FOODPAL_TRUSTED_PROXIES` to the proxy's address or network. Then FoodPal takes the visitor's address from the
  proxy's `X-Forwarded-For` header: its last entry, or, when that is one of your proxies too (a Cloudflare Tunnel in
  front of the proxy, say), the entry before it. Caddy, Traefik and Nginx Proxy Manager send the header; plain nginx
  needs `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;`, or it passes on whatever the visitor wrote.
  FoodPal believes the header only from those addresses, so set it only to your proxies: everyone else who can reach
  FoodPal could otherwise choose their address.
  With Docker, a whole range such as `172.16.0.0/12` also holds Docker's own gateway, and visits to a published port can
  arrive from it. Use a range only when FoodPal publishes no port and only the proxy reaches it on a Docker network;
  otherwise give the proxy's exact address.
- Every account can change and delete every recipe. Keep backups.
- `FOODPAL_PASSWORD` from older versions is no longer used. Remove it and create accounts instead.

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
