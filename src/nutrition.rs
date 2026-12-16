//! Units, scaling, nutrition totals and the USDA FoodData Central / Open Food Facts lookups.

use crate::db::{Item, known_allergens};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

pub const UNITS: [&str; 8] = ["g", "kg", "ml", "l", "tsp", "tbsp", "cup", "pc"];

/// Grams in one unit, or None when the unit cannot be converted (pc).
pub fn grams_per_unit(unit: &str) -> Option<f64> {
    match unit {
        "g" => Some(1.0),
        "kg" => Some(1000.0),
        // shortcut: every volume unit assumes water density (1 ml = 1 g); oil, honey, flour etc. will be off.
        "ml" => Some(1.0),
        "l" => Some(1000.0),
        "tsp" => Some(5.0),
        "tbsp" => Some(15.0),
        "cup" => Some(240.0),
        _ => None,
    }
}

/// Rescale a quantity written for `base` servings to `target` servings.
pub fn scale(quantity: f64, base: i64, target: i64) -> f64 {
    quantity * target as f64 / base as f64
}

/// At most 2 decimals, trailing zeros trimmed: 1.50 -> "1.5", 2.00 -> "2".
pub fn fmt_qty(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub kcal: f64,
    pub protein: f64,
    pub fat: f64,
    pub carbs: f64,
    /// True when some items (counted by piece) could not be included.
    pub skipped: bool,
}

impl Totals {
    pub fn scaled(self, factor: f64) -> Totals {
        Totals {
            kcal: self.kcal * factor,
            protein: self.protein * factor,
            fat: self.fat * factor,
            carbs: self.carbs * factor,
            skipped: self.skipped,
        }
    }
}

/// Nutrition of the whole recipe as written (base servings).
pub fn totals(items: &[Item]) -> Totals {
    let mut t = Totals::default();
    for i in items {
        let Some(grams) = grams_per_unit(&i.unit) else {
            t.skipped = true;
            continue;
        };
        let per100 = i.quantity * grams / 100.0;
        t.kcal += per100 * i.ingredient.kcal;
        t.protein += per100 * i.ingredient.protein;
        t.fat += per100 * i.ingredient.fat;
        t.carbs += per100 * i.ingredient.carbs;
    }
    t
}

/// A lookup result; nutrition is per 100 g. `allergens` is only filled by barcode lookups.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Hit {
    pub name: String,
    pub kcal: f64,
    pub protein: f64,
    pub fat: f64,
    pub carbs: f64,
    pub allergens: Vec<&'static str>,
}

pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("FoodPal/0.1 (self-hosted recipe app)")
        .timeout(Duration::from_secs(10))
        .build()
}

const USDA_SEARCH: &str = "https://api.nal.usda.gov/fdc/v1/foods/search";

/// Search USDA FoodData Central (public domain). Returns at most 5 hits.
/// A rate limit (429) or a rejected key (401/403) comes back as an error with that `status()`.
pub async fn lookup(client: &reqwest::Client, api_key: &str, q: &str) -> reqwest::Result<Vec<Hit>> {
    let v: Value = client
        .get(USDA_SEARCH)
        .query(&[("query", q), ("dataType", "Foundation,SR Legacy"), ("pageSize", "10"), ("api_key", api_key)])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_usda(&v))
}

/// One minimal USDA search to test an API key. Errors like `lookup`'s: a rejected key has `status()` 401/403.
pub async fn test_key(client: &reqwest::Client, api_key: &str) -> reqwest::Result<()> {
    client
        .get(USDA_SEARCH)
        .query(&[("query", "apple"), ("pageSize", "1"), ("api_key", api_key)])
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

/// Look up a product on Open Food Facts (data under ODbL). None if the barcode is unknown.
pub async fn barcode(client: &reqwest::Client, code: &str) -> reqwest::Result<Option<Hit>> {
    let r = client
        .get(format!("https://world.openfoodfacts.org/api/v2/product/{code}"))
        .query(&[("fields", "product_name,nutriments,allergens_tags,traces_tags")])
        .send()
        .await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(parse_product(&r.error_for_status()?.json().await?))
}

/// OFF sends nutriment values as numbers or as strings.
fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|x| x.is_finite() && *x >= 0.0)
}

/// Foods with calories; nutrients are picked by USDA nutrient number.
fn parse_usda(v: &Value) -> Vec<Hit> {
    v["foods"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = f["description"].as_str()?.trim();
            let get = |number: &str| {
                let n = f["foodNutrients"].as_array()?.iter().find(|n| n["nutrientNumber"] == number)?;
                num(&n["value"])
            };
            // Foundation foods usually have no 208; fall back to the Atwater energy values.
            let kcal = get("208").or_else(|| get("957")).or_else(|| get("958"))?;
            let or0 = |number: &str| get(number).unwrap_or(0.0);
            (!name.is_empty()).then(|| Hit {
                name: name.to_string(),
                kcal,
                protein: or0("203"),
                fat: or0("204"),
                carbs: or0("205"),
                allergens: Vec::new(),
            })
        })
        .take(5)
        .collect()
}

/// Maps an Open Food Facts allergen tag ("en:soybeans") to our key; None for unknown tags.
fn off_allergen(tag: &str) -> Option<&str> {
    Some(match tag.strip_prefix("en:")? {
        "soybeans" => "soy",
        "sesame-seeds" => "sesame",
        "sulphur-dioxide-and-sulphites" => "sulphites",
        key => key,
    })
}

/// An OFF product response; missing nutriments count as 0. None if OFF reports no product.
fn parse_product(v: &Value) -> Option<Hit> {
    if v["status"] != 1 {
        return None;
    }
    let p = &v["product"];
    let or0 = |key: &str| num(&p["nutriments"][key]).unwrap_or(0.0);
    // "May contain" traces count too: for allergies a missed allergen is worse than an extra one.
    let tags = ["allergens_tags", "traces_tags"].into_iter()
        .flat_map(|k| p[k].as_array().into_iter().flatten())
        .filter_map(|t| off_allergen(t.as_str()?));
    Some(Hit {
        name: p["product_name"].as_str().unwrap_or_default().trim().to_string(),
        kcal: or0("energy-kcal_100g"),
        protein: or0("proteins_100g"),
        fat: or0("fat_100g"),
        carbs: or0("carbohydrates_100g"),
        allergens: known_allergens(tags),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Ingredient;
    use serde_json::json;

    fn item(kcal: f64, quantity: f64, unit: &str) -> Item {
        Item {
            ingredient: Ingredient { id: 1, name: "x".into(), kcal, protein: kcal / 10.0, fat: 1.0, carbs: 2.0, allergens: Vec::new() },
            quantity,
            unit: unit.into(),
        }
    }

    #[test]
    fn unit_conversion() {
        for (unit, grams) in [("g", 1.0), ("kg", 1000.0), ("ml", 1.0), ("l", 1000.0), ("tsp", 5.0), ("tbsp", 15.0), ("cup", 240.0)] {
            assert_eq!(grams_per_unit(unit), Some(grams), "{unit}");
        }
        assert_eq!(grams_per_unit("pc"), None);
        assert_eq!(grams_per_unit("bogus"), None);
        assert!(UNITS.iter().all(|u| *u == "pc" || grams_per_unit(u).is_some()));
    }

    #[test]
    fn scaling() {
        assert_eq!(scale(200.0, 4, 8), 400.0);
        assert_eq!(scale(200.0, 4, 2), 100.0);
        assert_eq!(scale(200.0, 4, 4), 200.0);
        assert_eq!(scale(1.0, 3, 1), 1.0 / 3.0);
    }

    #[test]
    fn nutrition_totals() {
        // 200 g at 50 kcal/100 g = 100 kcal; 2 tbsp = 30 g at 100 kcal/100 g = 30 kcal.
        let t = totals(&[item(50.0, 200.0, "g"), item(100.0, 2.0, "tbsp")]);
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} != {b}");
        close(t.kcal, 130.0);
        close(t.protein, 13.0); // test items have protein = kcal / 10
        close(t.fat, 2.3); // 1 g fat per 100 g: 2 + 0.3
        close(t.carbs, 4.6); // 2 g carbs per 100 g: 4 + 0.6
        assert!(!t.skipped);

        // Pieces are excluded and flagged.
        let t = totals(&[item(50.0, 200.0, "g"), item(500.0, 3.0, "pc")]);
        assert_eq!(t.kcal, 100.0);
        assert!(t.skipped);

        let half = t.scaled(0.5);
        assert_eq!(half.kcal, 50.0);
        assert!(half.skipped);
        assert_eq!(totals(&[]), Totals::default());
    }

    #[test]
    fn quantity_formatting() {
        assert_eq!(fmt_qty(1.0), "1");
        assert_eq!(fmt_qty(1.5), "1.5");
        assert_eq!(fmt_qty(100.0), "100");
        assert_eq!(fmt_qty(0.333), "0.33");
        assert_eq!(fmt_qty(12.349), "12.35");
        assert_eq!(fmt_qty(0.004), "0");
        assert_eq!(fmt_qty(0.0), "0");
        assert_eq!(fmt_qty(2.10), "2.1");
    }

    fn hit(name: &str, kcal: f64, protein: f64, fat: f64, carbs: f64) -> Hit {
        Hit { name: name.into(), kcal, protein, fat, carbs, allergens: Vec::new() }
    }

    /// Trimmed from a real `foods/search?query=banana` / `query=chicken breast` response (DEMO_KEY, dataType Foundation,SR Legacy).
    const USDA_SAMPLE: &str = r#"{"foods": [
        {"description": "Bananas, raw", "dataType": "SR Legacy", "foodNutrients": [
            {"nutrientNumber": "205", "unitName": "G", "value": 22.8}, {"nutrientNumber": "208", "unitName": "KCAL", "value": 89.0},
            {"nutrientNumber": "203", "unitName": "G", "value": 1.09}, {"nutrientNumber": "204", "unitName": "G", "value": 0.33}]},
        {"description": "Chicken, breast, boneless, skinless, raw", "dataType": "Foundation", "foodNutrients": [
            {"nutrientNumber": "204", "unitName": "G", "value": 1.93}, {"nutrientNumber": "203", "unitName": "G", "value": 22.5},
            {"nutrientNumber": "205", "unitName": "G", "value": 0.0}, {"nutrientNumber": "957", "unitName": "KCAL", "value": 106},
            {"nutrientNumber": "958", "unitName": "KCAL", "value": 112}]},
        {"description": "Lunchmeat, chicken breast, sliced", "dataType": "Foundation", "foodNutrients": [
            {"nutrientNumber": "204", "unitName": "G", "value": 2.46}, {"nutrientNumber": "203", "unitName": "G", "value": 16.4},
            {"nutrientNumber": "205", "unitName": "G", "value": 3.1}, {"nutrientNumber": "957", "unitName": "KCAL", "value": 100}]}]}"#;

    #[test]
    fn usda_parsing() {
        let v: Value = serde_json::from_str(USDA_SAMPLE).unwrap();
        assert_eq!(
            parse_usda(&v),
            vec![
                hit("Bananas, raw", 89.0, 1.09, 0.33, 22.8),
                hit("Chicken, breast, boneless, skinless, raw", 106.0, 22.5, 1.93, 0.0), // 957 beats 958
                hit("Lunchmeat, chicken breast, sliced", 100.0, 16.4, 2.46, 3.1),
            ]
        );
    }

    #[test]
    fn usda_skips_foods_without_kcal_and_caps_at_five() {
        let v = json!({"foods": [
            {"description": "No energy", "foodNutrients": [{"nutrientNumber": "203", "value": 1}]},
            {"description": "Only 958", "foodNutrients": [{"nutrientNumber": "958", "value": 50}]},
            {"description": " ", "foodNutrients": [{"nutrientNumber": "208", "value": 50}]},
            {"foodNutrients": [{"nutrientNumber": "208", "value": 50}]},
            {"description": "Water", "foodNutrients": [{"nutrientNumber": "208", "value": 0}]},
        ]});
        assert_eq!(parse_usda(&v), vec![hit("Only 958", 50.0, 0.0, 0.0, 0.0), hit("Water", 0.0, 0.0, 0.0, 0.0)]);
        let many = json!({"foods": (0..9).map(|i| json!({"description": format!("F{i}"), "foodNutrients": [{"nutrientNumber": "208", "value": i}]})).collect::<Vec<_>>()});
        assert_eq!(parse_usda(&many).len(), 5);
        assert!(parse_usda(&json!({})).is_empty());
    }

    #[test]
    fn off_product_parsing() {
        // Real Nutella response, nutriments trimmed: milk and soy only appear under traces_tags.
        let v = json!({"code": "3017624010701", "status": 1, "status_verbose": "product found", "product": {
            "product_name": "Nutella", "allergens_tags": ["en:nuts"], "traces_tags": ["en:milk", "en:soybeans"],
            "nutriments": {"energy-kcal_100g": 539, "proteins_100g": 6.3, "fat_100g": 30.9, "carbohydrates_100g": 57.5}}});
        assert_eq!(parse_product(&v), Some(Hit { allergens: vec!["soy", "milk", "nuts"], ..hit("Nutella", 539.0, 6.3, 30.9, 57.5) }));

        // Missing nutriments and name become 0 / empty; string numbers are accepted.
        let v = json!({"status": 1, "product": {"allergens_tags": [], "nutriments": {"fat_100g": "2.5"}}});
        assert_eq!(parse_product(&v), Some(hit("", 0.0, 0.0, 2.5, 0.0)));

        assert_eq!(parse_product(&json!({"code": "00000000", "status": 0, "status_verbose": "no code or invalid code"})), None);
        assert_eq!(parse_product(&json!({})), None);
    }

    #[test]
    fn off_allergen_tags_map_to_keys() {
        let tags = [
            "en:gluten", "en:crustaceans", "en:eggs", "en:fish", "en:peanuts", "en:soybeans", "en:milk", "en:nuts",
            "en:celery", "en:mustard", "en:sesame-seeds", "en:sulphur-dioxide-and-sulphites", "en:lupin", "en:molluscs",
        ];
        let v = json!({"status": 1, "product": {"allergens_tags": tags}});
        let keys: Vec<_> = crate::db::ALLERGENS.iter().map(|(k, _)| *k).collect();
        assert_eq!(parse_product(&v).unwrap().allergens, keys);

        // Unknown tags, other languages and untagged strings are ignored.
        let v = json!({"status": 1, "product": {"allergens_tags": ["en:kiwi", "fr:lait", "milk", "", 5, "en:soybeans"]}});
        assert_eq!(parse_product(&v).unwrap().allergens, ["soy"]);
    }
}
