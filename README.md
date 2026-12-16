# FoodPal

A small self-hostable recipe app: keep ingredients with nutrition data, build recipes from them,
scale servings, and see calories and macros per serving. Rust, axum, SQLite, server-rendered HTML.

## Features

- Ingredients with nutrition per 100 g, filled in by hand or from a database lookup (see [Nutrition data](#nutrition-data)).
- Recipes with ingredient quantities in g, kg, ml, l, tsp, tbsp, cup or pieces, numbered steps, favorites and cloning.
- Servings scaler: quantities and totals follow the number of servings; calories and macros are shown per serving.
- The 14 EU allergens: tick them per ingredient (or fill them from a barcode lookup). Recipes show the union of their ingredients' allergens, and the recipe list can hide recipes containing selected allergens.
- Light and dark mode, works on phones, no JavaScript framework or external assets.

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

| Variable           | Default        | Meaning                                                    |
|--------------------|----------------|------------------------------------------------------------|
| `FOODPAL_DB`       | `foodpal.db`   | Path of the SQLite database file                           |
| `FOODPAL_ADDR`     | `0.0.0.0:8080` | Address and port to listen on                              |
| `FOODPAL_USDA_KEY` | `DEMO_KEY`     | API key for the USDA FoodData Central name lookup          |

The default `DEMO_KEY` works without signing up but is heavily rate-limited (only a handful of requests per hour), so the name
lookup soon answers "Lookup limit reached". Get a free key at <https://fdc.nal.usda.gov/api-key-signup> and set it, for example
`FOODPAL_USDA_KEY=... cargo run --release` or `docker run -e FOODPAL_USDA_KEY=... ...`.

The Docker image sets `FOODPAL_DB=/data/foodpal.db`. There is no authentication; do not expose it to the internet as is.
Databases from earlier versions are upgraded automatically on start (the allergens column is added).

## Nutrition data

The ingredient form has a "Fill from database" panel; values are always editable by hand and nothing is stored except what you save.

- **Name search**: "Look up nutrition" searches [USDA FoodData Central](https://fdc.nal.usda.gov/) (Foundation and SR Legacy foods,
  public domain / CC0). Picking a result fills the nutrition fields, not the name.
- **Barcode**: "Look up barcode" (8 to 14 digits) fetches the product from [Open Food Facts](https://world.openfoodfacts.org/)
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
