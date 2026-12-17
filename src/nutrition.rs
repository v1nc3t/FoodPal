//! Units, scaling, nutrition totals, the bundled Livsmedelsverket food list and the Open Food Facts barcode lookup.

use crate::db::{Item, known_allergens};
use serde::Serialize;
use serde_json::Value;
use std::sync::LazyLock;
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

// ---------- bundled food list (Livsmedelsverket) ----------

/// One food of the bundled Swedish Food Agency list; nutrition per 100 g.
struct Food {
    name: String,
    lower: String,
    kcal: f64,
    protein: f64,
    fat: f64,
    carbs: f64,
}

struct FoodList {
    /// "YYYY-MM-DD" from the file's comment line, or "unknown".
    version: String,
    foods: Vec<Food>,
}

/// `src/assets/foods.tsv`, written by `tools/fetch_food_data.py`; parsed on first use.
static FOODS: LazyLock<FoodList> = LazyLock::new(|| parse_foods(include_str!("assets/foods.tsv")));

/// Number of foods in the bundled list.
pub fn food_count() -> usize {
    FOODS.foods.len()
}

/// Version date ("YYYY-MM-DD") of the bundled Livsmedelsverket data.
pub fn food_data_version() -> &'static str {
    &FOODS.version
}

/// Parses the TSV: `#` lines are comments (one carries "Data version YYYY-MM-DD"), and every line that is not
/// name + four non-negative numbers is skipped, which also drops the `name kcal ...` header.
fn parse_foods(text: &str) -> FoodList {
    let mut list = FoodList { version: "unknown".into(), foods: Vec::new() };
    for line in text.lines() {
        if let Some(comment) = line.strip_prefix('#') {
            let date = comment.split_once("Data version ").and_then(|(_, rest)| rest.get(..10));
            if let Some(date) = date.filter(|d| d.bytes().all(|b| b.is_ascii_digit() || b == b'-')) {
                list.version = date.into();
            }
            continue;
        }
        let [name, kcal, protein, fat, carbs] = line.split('\t').collect::<Vec<_>>()[..] else {
            continue;
        };
        let num = |s: &str| s.trim().parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0);
        let (Some(kcal), Some(protein), Some(fat), Some(carbs)) = (num(kcal), num(protein), num(fat), num(carbs)) else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() {
            list.foods.push(Food { name: name.into(), lower: name.to_lowercase(), kcal, protein, fat, carbs });
        }
    }
    list
}

const MAX_HITS: usize = 8;

/// Search the bundled food list by name, offline. Every word of the query must occur in the name (case-insensitive).
/// Best first: the exact name, names starting with the query, names with every word at a word start, the rest;
/// then shorter names, then alphabetical. At most 8 hits; a blank query finds nothing.
pub fn search(q: &str) -> Vec<Hit> {
    search_in(&FOODS.foods, q)
}

fn search_in(foods: &[Food], q: &str) -> Vec<Hit> {
    let q = q.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let phrase = words.join(" ");
    let mut found: Vec<(u8, &Food)> = foods
        .iter()
        .filter(|f| words.iter().all(|w| f.lower.contains(w)))
        .map(|f| {
            let rank = if f.lower == phrase {
                0
            } else if f.lower.starts_with(&phrase) {
                1
            } else if words.iter().all(|w| at_word_start(&f.lower, w)) {
                2
            } else {
                3
            };
            (rank, f)
        })
        .collect();
    found.sort_by_cached_key(|&(rank, f)| (rank, f.lower.chars().count(), f.lower.as_str()));
    found
        .into_iter()
        .take(MAX_HITS)
        .map(|(_, f)| Hit { name: f.name.clone(), kcal: f.kcal, protein: f.protein, fat: f.fat, carbs: f.carbs, ..Hit::default() })
        .collect()
}

/// True if `word` occurs in `hay` right after a non-letter-or-digit (or at the start).
fn at_word_start(hay: &str, word: &str) -> bool {
    hay.match_indices(word)
        .any(|(i, _)| hay[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric()))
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

    fn tsv(lines: &[&str]) -> String {
        lines.join("\n")
    }

    #[test]
    fn food_list_parsing() {
        let list = parse_foods(&tsv(&[
            "# Source: Livsmedelsverket. Data version 2026-06-29, fetched 2026-12-17.",
            "name\tkcal\tprotein\tfat\tcarbs",
            "Banana\t95\t1.2\t0.3\t20.9",
            "  Olive oil \t884\t0\t100\t0",
            "Too few columns\t10\t1",
            "Too many columns\t10\t1\t1\t1\t1",
            "Not a number\tabc\t1\t1\t1",
            "Negative\t-5\t1\t1\t1",
            "\t10\t1\t1\t1",
            "",
            "# another comment\tis ignored",
            "Water\t0\t0\t0\t0",
        ]));
        assert_eq!(list.version, "2026-06-29");
        let names: Vec<_> = list.foods.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Banana", "Olive oil", "Water"]);
        let banana = &list.foods[0];
        assert_eq!((banana.kcal, banana.protein, banana.fat, banana.carbs), (95.0, 1.2, 0.3, 20.9));
        assert_eq!(banana.lower, "banana");

        let none = parse_foods("# no version here\nname\tkcal\tprotein\tfat\tcarbs\n");
        assert_eq!((none.version.as_str(), none.foods.len()), ("unknown", 0));
        assert_eq!(parse_foods("# Data version 20x6\n").version, "unknown");
        assert!(parse_foods("").foods.is_empty());
    }

    fn fixture() -> FoodList {
        parse_foods(&tsv(&[
            "Banana bread\t300\t5\t10\t45",
            "Dried banana\t340\t3\t1\t80",
            "Banana\t95\t1.2\t0.3\t20.9",
            "Plantain, banana type\t120\t1\t0\t30",
            "Olive, green\t145\t1\t15\t4",
            "Oil, olive\t884\t0\t100\t0",
            "Olive oil\t884\t0\t100\t0",
            "Rapeseed oil\t884\t0\t100\t0",
            "Extra virgin olive oil\t884\t0\t100\t0",
        ]))
    }

    fn names(foods: &[Food], q: &str) -> Vec<String> {
        search_in(foods, q).into_iter().map(|h| h.name).collect()
    }

    #[test]
    fn search_ranking() {
        let f = fixture().foods;
        // Exact name, then names starting with the query (shorter first), then word starts, then the rest.
        assert_eq!(names(&f, "banana"), ["Banana", "Banana bread", "Dried banana", "Plantain, banana type"]);
        // Case does not matter, nor does extra whitespace.
        assert_eq!(names(&f, "BANANA"), names(&f, "banana"));
        assert_eq!(names(&f, "  Banana  "), names(&f, "banana"));
        // Every word must occur, in any order.
        assert_eq!(names(&f, "olive oil"), ["Olive oil", "Oil, olive", "Extra virgin olive oil"]);
        assert_eq!(names(&f, "oil olive"), ["Olive oil", "Oil, olive", "Extra virgin olive oil"]); // same rank: shorter first
        // Substrings inside a word match, but rank after word starts.
        assert_eq!(names(&f, "nana"), ["Banana", "Banana bread", "Dried banana", "Plantain, banana type"]);
        assert_eq!(names(&f, "oil")[0], "Oil, olive");
        assert!(names(&f, "pizza").is_empty());
        assert!(names(&f, "banana pizza").is_empty());
    }

    #[test]
    fn search_blank_cap_and_fields() {
        let f = fixture().foods;
        assert!(search_in(&f, "").is_empty());
        assert!(search_in(&f, "  \t ").is_empty());

        let many = parse_foods(&(0..20).map(|i| format!("Apple {i:02}\t50\t0\t0\t12")).collect::<Vec<_>>().join("\n")).foods;
        let hits = names(&many, "apple");
        assert_eq!(hits.len(), 8);
        assert_eq!(hits[0], "Apple 00"); // same length: alphabetical

        let hit = &search_in(&f, "banana")[0];
        assert_eq!(*hit, Hit { name: "Banana".into(), kcal: 95.0, protein: 1.2, fat: 0.3, carbs: 20.9, allergens: Vec::new() });
    }

    #[test]
    fn bundled_food_list() {
        assert!(food_count() > 2000, "{} foods", food_count());
        assert!(food_data_version().len() == 10 && food_data_version().starts_with("20"), "{}", food_data_version());
        assert!(FOODS.foods.iter().all(|f| !f.name.is_empty() && f.kcal < 1000.0 && f.protein + f.fat + f.carbs < 150.0));

        let banana = search("banana");
        assert_eq!(banana[0].name, "Banana");
        assert!(banana[0].kcal > 50.0 && banana[0].kcal < 150.0, "{:?}", banana[0]);
        let oil = search("olive oil");
        assert!(!oil.is_empty() && oil.iter().all(|h| h.name.to_lowercase().contains("olive") && h.name.to_lowercase().contains("oil")));
        assert!(search("BANANA") == banana && search("").is_empty());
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
