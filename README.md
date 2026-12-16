# FoodPal

A small self-hostable recipe app: keep ingredients with nutrition data, build recipes from them,
scale servings, and see calories and macros per serving. Rust, axum, SQLite, server-rendered HTML.

## Run

```sh
cargo run --release        # http://localhost:8080
```

With Docker (data is kept in the `foodpal-data` volume):

```sh
docker build -t foodpal .
docker run --init -d -p 8080:8080 -v foodpal-data:/data foodpal
```

## Configuration

| Variable       | Default       | Meaning                                  |
|----------------|---------------|------------------------------------------|
| `FOODPAL_DB`   | `foodpal.db`  | Path of the SQLite database file         |
| `FOODPAL_ADDR` | `0.0.0.0:8080`| Address and port to listen on            |

The Docker image sets `FOODPAL_DB=/data/foodpal.db`. There is no authentication; do not expose it to the internet as is.

## Nutrition data

The "Look up nutrition" button on the ingredient form searches [Open Food Facts](https://world.openfoodfacts.org/)
(data under the [ODbL](https://opendatacommons.org/licenses/odbl/1-0/)). Values are always editable by hand.
Volume units are converted to grams assuming water density, so calories for oil, flour, etc. are approximate;
ingredients counted in pieces are left out of the totals.

## History

The previous Java version lives on branch `cesp-tudelft-team45` / tag `cesp-tudelft-team45-final`.

## License

Apache-2.0, see `LICENSE`.
