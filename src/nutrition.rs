//! Units, scaling, nutrition totals and the Open Food Facts lookup.

use crate::db::Item;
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

#[derive(Debug, PartialEq, Serialize)]
pub struct Hit {
    pub name: String,
    pub kcal: f64,
    pub protein: f64,
    pub fat: f64,
    pub carbs: f64,
}

pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("FoodPal/0.1 (self-hosted recipe app)")
        .timeout(Duration::from_secs(10))
        .build()
}

/// Search Open Food Facts (data under ODbL). Returns at most 5 hits.
pub async fn lookup(client: &reqwest::Client, q: &str) -> reqwest::Result<Vec<Hit>> {
    let v: Value = client
        .get("https://world.openfoodfacts.org/cgi/search.pl")
        .query(&[
            ("search_terms", q),
            ("search_simple", "1"),
            ("action", "process"),
            ("json", "1"),
            ("page_size", "10"),
            ("fields", "product_name,nutriments"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_hits(&v))
}

/// OFF sends nutriment values as numbers or as strings.
fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|x| x.is_finite() && *x >= 0.0)
}

fn parse_hits(v: &Value) -> Vec<Hit> {
    v["products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = p["product_name"].as_str()?.trim();
            let n = &p["nutriments"];
            let kcal = num(&n["energy-kcal_100g"])?;
            let or0 = |key: &str| num(&n[key]).unwrap_or(0.0);
            (!name.is_empty()).then(|| Hit {
                name: name.to_string(),
                kcal,
                protein: or0("proteins_100g"),
                fat: or0("fat_100g"),
                carbs: or0("carbohydrates_100g"),
            })
        })
        .take(5)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Ingredient;
    use serde_json::json;

    fn item(kcal: f64, quantity: f64, unit: &str) -> Item {
        Item {
            ingredient: Ingredient { id: 1, name: "x".into(), kcal, protein: kcal / 10.0, fat: 1.0, carbs: 2.0 },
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

    #[test]
    fn off_parsing() {
        let v = json!({"products": [
            {"product_name": "Banana", "nutriments": {"energy-kcal_100g": 89, "proteins_100g": "1.1", "fat_100g": 0.3, "carbohydrates_100g": 23}},
            {"product_name": "", "nutriments": {"energy-kcal_100g": 10}},
            {"nutriments": {"energy-kcal_100g": 10}},
            {"product_name": "No kcal", "nutriments": {}},
        ]});
        assert_eq!(
            parse_hits(&v),
            vec![Hit { name: "Banana".into(), kcal: 89.0, protein: 1.1, fat: 0.3, carbs: 23.0 }]
        );
        assert!(parse_hits(&json!({})).is_empty());
    }
}
