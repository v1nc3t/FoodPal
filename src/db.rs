//! SQLite schema, model structs and queries.

use rusqlite::{Connection, OptionalExtension, Result, Row, params};

/// The 14 EU allergens as (key, label); the single source of truth for storage, forms and display.
pub const ALLERGENS: [(&str, &str); 14] = [
    ("gluten", "Gluten"),
    ("crustaceans", "Crustaceans"),
    ("eggs", "Eggs"),
    ("fish", "Fish"),
    ("peanuts", "Peanuts"),
    ("soy", "Soy"),
    ("milk", "Milk"),
    ("nuts", "Tree nuts"),
    ("celery", "Celery"),
    ("mustard", "Mustard"),
    ("sesame", "Sesame"),
    ("sulphites", "Sulphites"),
    ("lupin", "Lupin"),
    ("molluscs", "Molluscs"),
];

/// Keeps only known allergen keys, without duplicates, in `ALLERGENS` order.
pub fn known_allergens<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let keys: Vec<&str> = keys.into_iter().collect();
    ALLERGENS.iter().map(|(k, _)| *k).filter(|k| keys.contains(k)).collect()
}

/// Union of the allergens of all ingredients of a recipe.
pub fn recipe_allergens(items: &[Item]) -> Vec<&'static str> {
    known_allergens(items.iter().flat_map(|i| i.ingredient.allergens.iter().copied()))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ingredient {
    pub id: i64,
    pub name: String,
    pub kcal: f64,
    pub protein: f64,
    pub fat: f64,
    pub carbs: f64,
    pub allergens: Vec<&'static str>,
}

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: i64,
    pub title: String,
    pub servings: i64,
    pub steps: String,
    pub favorite: bool,
}

/// One ingredient line of a recipe, with the ingredient's nutrition attached.
#[derive(Clone, Debug)]
pub struct Item {
    pub ingredient: Ingredient,
    pub quantity: f64,
    pub unit: String,
}

pub struct RecipeInput {
    pub title: String,
    pub servings: i64,
    pub steps: String,
    /// (ingredient_id, quantity, unit)
    pub items: Vec<(i64, f64, String)>,
}

pub fn open(path: &str) -> Result<Connection> {
    let c = Connection::open(path)?;
    init(&c)?;
    Ok(c)
}

pub fn init(c: &Connection) -> Result<()> {
    c.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS ingredient (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL UNIQUE,
             kcal REAL NOT NULL DEFAULT 0,
             protein REAL NOT NULL DEFAULT 0,
             fat REAL NOT NULL DEFAULT 0,
             carbs REAL NOT NULL DEFAULT 0,
             allergens TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS recipe (
             id INTEGER PRIMARY KEY,
             title TEXT NOT NULL,
             servings INTEGER NOT NULL CHECK (servings >= 1),
             steps TEXT NOT NULL DEFAULT '',
             favorite INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS recipe_ingredient (
             recipe_id INTEGER NOT NULL REFERENCES recipe(id) ON DELETE CASCADE,
             ingredient_id INTEGER NOT NULL REFERENCES ingredient(id) ON DELETE RESTRICT,
             quantity REAL NOT NULL,
             unit TEXT NOT NULL,
             position INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
    )?;
    // Databases from before allergens existed keep their old table (CREATE IF NOT EXISTS), so add the column.
    let has_column: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('ingredient') WHERE name = 'allergens'",
        [],
        |r| r.get(0),
    )?;
    if has_column == 0 {
        c.execute("ALTER TABLE ingredient ADD COLUMN allergens TEXT NOT NULL DEFAULT ''", [])?;
    }
    Ok(())
}

pub fn is_constraint(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// `%q%` pattern for LIKE ... ESCAPE '\' with wildcards in `q` neutralised.
fn like(q: &str) -> String {
    let q = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{q}%")
}

fn ingredient_row(r: &Row) -> Result<Ingredient> {
    Ok(Ingredient {
        id: r.get(0)?,
        name: r.get(1)?,
        kcal: r.get(2)?,
        protein: r.get(3)?,
        fat: r.get(4)?,
        carbs: r.get(5)?,
        allergens: known_allergens(r.get::<_, String>(6)?.split(',')),
    })
}

pub fn ingredients(c: &Connection, q: &str) -> Result<Vec<Ingredient>> {
    c.prepare(
        "SELECT id, name, kcal, protein, fat, carbs, allergens FROM ingredient
         WHERE name LIKE ?1 ESCAPE '\\' ORDER BY name COLLATE NOCASE",
    )?
    .query_map([like(q)], ingredient_row)?
    .collect()
}

pub fn ingredient(c: &Connection, id: i64) -> Result<Option<Ingredient>> {
    c.query_row(
        "SELECT id, name, kcal, protein, fat, carbs, allergens FROM ingredient WHERE id = ?1",
        [id],
        ingredient_row,
    )
    .optional()
}

/// Insert (id = None) or update. The `id` field of `i` is ignored.
pub fn save_ingredient(c: &Connection, id: Option<i64>, i: &Ingredient) -> Result<i64> {
    match id {
        Some(id) => {
            c.execute(
                "UPDATE ingredient SET name = ?1, kcal = ?2, protein = ?3, fat = ?4, carbs = ?5, allergens = ?6 WHERE id = ?7",
                params![i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens.join(","), id],
            )?;
            Ok(id)
        }
        None => {
            c.execute(
                "INSERT INTO ingredient (name, kcal, protein, fat, carbs, allergens) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens.join(",")],
            )?;
            Ok(c.last_insert_rowid())
        }
    }
}

/// Titles of recipes using the ingredient.
pub fn recipes_using(c: &Connection, id: i64) -> Result<Vec<String>> {
    c.prepare(
        "SELECT DISTINCT r.title FROM recipe r JOIN recipe_ingredient ri ON ri.recipe_id = r.id
         WHERE ri.ingredient_id = ?1 ORDER BY r.title COLLATE NOCASE",
    )?
    .query_map([id], |r| r.get(0))?
    .collect()
}

/// Deletes the ingredient. If recipes still use it (ON DELETE RESTRICT) nothing is
/// deleted and their titles are returned; an empty Vec means it was deleted.
pub fn delete_ingredient(c: &Connection, id: i64) -> Result<Vec<String>> {
    match c.execute("DELETE FROM ingredient WHERE id = ?1", [id]) {
        Err(e) if is_constraint(&e) => recipes_using(c, id),
        r => r.map(|_| Vec::new()),
    }
}

fn recipe_row(r: &Row) -> Result<Recipe> {
    Ok(Recipe {
        id: r.get(0)?,
        title: r.get(1)?,
        servings: r.get(2)?,
        steps: r.get(3)?,
        favorite: r.get(4)?,
    })
}

/// Favorites first, then alphabetical.
pub fn recipes(c: &Connection, q: &str) -> Result<Vec<Recipe>> {
    c.prepare(
        "SELECT id, title, servings, steps, favorite FROM recipe
         WHERE title LIKE ?1 ESCAPE '\\' ORDER BY favorite DESC, title COLLATE NOCASE",
    )?
    .query_map([like(q)], recipe_row)?
    .collect()
}

pub fn recipe(c: &Connection, id: i64) -> Result<Option<Recipe>> {
    c.query_row(
        "SELECT id, title, servings, steps, favorite FROM recipe WHERE id = ?1",
        [id],
        recipe_row,
    )
    .optional()
}

pub fn items(c: &Connection, recipe_id: i64) -> Result<Vec<Item>> {
    c.prepare(
        "SELECT i.id, i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens, ri.quantity, ri.unit
         FROM recipe_ingredient ri JOIN ingredient i ON i.id = ri.ingredient_id
         WHERE ri.recipe_id = ?1 ORDER BY ri.position",
    )?
    .query_map([recipe_id], |r| {
        Ok(Item { ingredient: ingredient_row(r)?, quantity: r.get(7)?, unit: r.get(8)? })
    })?
    .collect()
}

/// Insert (id = None) or replace all fields and ingredient lines of an existing recipe.
pub fn save_recipe(c: &Connection, id: Option<i64>, r: &RecipeInput) -> Result<i64> {
    let tx = c.unchecked_transaction()?;
    let id = match id {
        Some(id) => {
            tx.execute(
                "UPDATE recipe SET title = ?1, servings = ?2, steps = ?3 WHERE id = ?4",
                params![r.title, r.servings, r.steps, id],
            )?;
            tx.execute("DELETE FROM recipe_ingredient WHERE recipe_id = ?1", [id])?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO recipe (title, servings, steps) VALUES (?1, ?2, ?3)",
                params![r.title, r.servings, r.steps],
            )?;
            tx.last_insert_rowid()
        }
    };
    for (pos, (ingredient_id, quantity, unit)) in r.items.iter().enumerate() {
        tx.execute(
            "INSERT INTO recipe_ingredient (recipe_id, ingredient_id, quantity, unit, position)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, ingredient_id, quantity, unit, pos as i64],
        )?;
    }
    tx.commit()?;
    Ok(id)
}

pub fn delete_recipe(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM recipe WHERE id = ?1", [id])?;
    Ok(())
}

/// Returns false if the recipe does not exist.
pub fn toggle_favorite(c: &Connection, id: i64) -> Result<bool> {
    Ok(c.execute("UPDATE recipe SET favorite = 1 - favorite WHERE id = ?1", [id])? > 0)
}

/// Copies a recipe as "Copy of <title>" (not a favorite). None if it does not exist.
pub fn clone_recipe(c: &Connection, id: i64) -> Result<Option<i64>> {
    let tx = c.unchecked_transaction()?;
    let copied = tx.execute(
        "INSERT INTO recipe (title, servings, steps) SELECT 'Copy of ' || title, servings, steps FROM recipe WHERE id = ?1",
        [id],
    )?;
    if copied == 0 {
        return Ok(None);
    }
    let new_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO recipe_ingredient (recipe_id, ingredient_id, quantity, unit, position)
         SELECT ?1, ingredient_id, quantity, unit, position FROM recipe_ingredient WHERE recipe_id = ?2",
        [new_id, id],
    )?;
    tx.commit()?;
    Ok(Some(new_id))
}

pub fn setting(c: &Connection, key: &str) -> Result<Option<String>> {
    c.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| r.get(0)).optional()
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.execute("INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)", [key, value])?;
    Ok(())
}

pub fn delete_setting(c: &Connection, key: &str) -> Result<()> {
    c.execute("DELETE FROM setting WHERE key = ?1", [key])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        init(&c).unwrap();
        c
    }

    fn flour() -> Ingredient {
        Ingredient { id: 0, name: "Flour".into(), kcal: 364.0, protein: 10.0, fat: 1.0, carbs: 76.0, allergens: vec!["gluten"] }
    }

    fn cake(ingredient_id: i64) -> RecipeInput {
        RecipeInput {
            title: "Cake".into(),
            servings: 4,
            steps: "Mix\nBake".into(),
            items: vec![(ingredient_id, 200.0, "g".into())],
        }
    }

    #[test]
    fn round_trip() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let got = ingredient(&c, flour_id).unwrap().unwrap();
        assert_eq!(got, Ingredient { id: flour_id, ..flour() });
        assert!(ingredient(&c, 999).unwrap().is_none());

        // Names are unique.
        assert!(is_constraint(&save_ingredient(&c, None, &flour()).unwrap_err()));

        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        let r = recipe(&c, id).unwrap().unwrap();
        assert_eq!((r.title.as_str(), r.servings, r.steps.as_str(), r.favorite), ("Cake", 4, "Mix\nBake", false));
        let its = items(&c, id).unwrap();
        assert_eq!(its.len(), 1);
        assert_eq!((its[0].quantity, its[0].unit.as_str(), its[0].ingredient.name.as_str()), (200.0, "g", "Flour"));

        // Update replaces the ingredient lines.
        let mut upd = cake(flour_id);
        upd.title = "Big cake".into();
        upd.items.clear();
        save_recipe(&c, Some(id), &upd).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().title, "Big cake");
        assert!(items(&c, id).unwrap().is_empty());
        save_recipe(&c, Some(id), &cake(flour_id)).unwrap();

        // Search is case-insensitive and wildcards are literal; favorites sort first.
        assert_eq!(recipes(&c, "CAK").unwrap().len(), 1);
        assert!(recipes(&c, "%").unwrap().is_empty());
        let copy = clone_recipe(&c, id).unwrap().unwrap();
        assert_eq!(recipe(&c, copy).unwrap().unwrap().title, "Copy of Cake");
        assert_eq!(items(&c, copy).unwrap().len(), 1);
        assert!(clone_recipe(&c, 999).unwrap().is_none());
        assert!(toggle_favorite(&c, copy).unwrap());
        assert!(!toggle_favorite(&c, 999).unwrap());
        let titles: Vec<_> = recipes(&c, "").unwrap().into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Copy of Cake", "Cake"]);
    }

    #[test]
    fn deleting_ingredient_in_use_is_blocked() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        let copy = clone_recipe(&c, id).unwrap().unwrap();

        assert_eq!(delete_ingredient(&c, flour_id).unwrap(), ["Cake", "Copy of Cake"]);
        assert!(ingredient(&c, flour_id).unwrap().is_some());

        // Deleting recipes cascades to their lines and frees the ingredient.
        delete_recipe(&c, id).unwrap();
        delete_recipe(&c, copy).unwrap();
        let lines: i64 = c.query_row("SELECT COUNT(*) FROM recipe_ingredient", [], |r| r.get(0)).unwrap();
        assert_eq!(lines, 0);
        assert!(delete_ingredient(&c, flour_id).unwrap().is_empty());
        assert!(ingredient(&c, flour_id).unwrap().is_none());
    }

    #[test]
    fn allergen_keys_are_validated_and_ordered() {
        assert_eq!(known_allergens(["milk", "bogus", "gluten", "milk", "", "Gluten"]), ["gluten", "milk"]);
        assert!(known_allergens([]).is_empty());
        assert_eq!(known_allergens(ALLERGENS.iter().rev().map(|(k, _)| *k)).len(), 14);
        // Unknown keys in the database are dropped on read.
        let c = mem();
        c.execute("INSERT INTO ingredient (name, allergens) VALUES ('X', 'milk,bogus,eggs')", []).unwrap();
        assert_eq!(ingredients(&c, "X").unwrap()[0].allergens, ["eggs", "milk"]);
    }

    #[test]
    fn allergens_round_trip_and_recipe_union() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let milk = Ingredient { name: "Milk".into(), allergens: vec!["eggs", "milk"], ..flour() };
        let milk_id = save_ingredient(&c, None, &milk).unwrap();
        assert_eq!(ingredient(&c, milk_id).unwrap().unwrap().allergens, ["eggs", "milk"]);
        save_ingredient(&c, Some(milk_id), &Ingredient { allergens: vec![], ..milk.clone() }).unwrap();
        assert!(ingredient(&c, milk_id).unwrap().unwrap().allergens.is_empty());
        save_ingredient(&c, Some(milk_id), &milk).unwrap();

        let both = RecipeInput { items: vec![(flour_id, 1.0, "g".into()), (milk_id, 1.0, "g".into())], ..cake(flour_id) };
        let id = save_recipe(&c, None, &both).unwrap();
        assert_eq!(recipe_allergens(&items(&c, id).unwrap()), ["gluten", "eggs", "milk"]);
        assert!(recipe_allergens(&[]).is_empty());
    }

    #[test]
    fn settings_round_trip() {
        let c = mem();
        assert_eq!(setting(&c, "k").unwrap(), None);
        set_setting(&c, "k", "one").unwrap();
        set_setting(&c, "k", "two").unwrap();
        assert_eq!(setting(&c, "k").unwrap().as_deref(), Some("two"));
        delete_setting(&c, "k").unwrap();
        delete_setting(&c, "k").unwrap(); // deleting a missing key is fine
        assert_eq!(setting(&c, "k").unwrap(), None);
    }

    #[test]
    fn old_database_gets_allergens_column() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ingredient (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, kcal REAL NOT NULL DEFAULT 0,
                 protein REAL NOT NULL DEFAULT 0, fat REAL NOT NULL DEFAULT 0, carbs REAL NOT NULL DEFAULT 0);
             INSERT INTO ingredient (name, kcal) VALUES ('Old rice', 130);",
        )
        .unwrap();
        init(&c).unwrap();
        init(&c).unwrap(); // running it again must not fail
        let old = ingredients(&c, "").unwrap();
        assert_eq!((old[0].name.as_str(), old[0].kcal), ("Old rice", 130.0));
        assert!(old[0].allergens.is_empty());
        save_ingredient(&c, Some(old[0].id), &Ingredient { name: "Old rice".into(), allergens: vec!["fish"], ..flour() }).unwrap();
        assert_eq!(ingredient(&c, old[0].id).unwrap().unwrap().allergens, ["fish"]);
    }
}
