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
    ALLERGENS
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| keys.contains(k))
        .collect()
}

/// Union of the allergens of all ingredients of a recipe.
pub fn recipe_allergens(items: &[Item]) -> Vec<&'static str> {
    known_allergens(
        items
            .iter()
            .flat_map(|i| i.ingredient.allergens.iter().copied()),
    )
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
    pub folder_id: Option<i64>,
}

/// A folder (one level, no nesting) with the number of recipes in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    pub count: i64,
}

/// Which recipes the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Scope {
    #[default]
    All,
    Favorites,
    Unfiled,
    Folder(i64),
}

/// Recipe counts for the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub all: i64,
    pub favorites: i64,
    pub unfiled: i64,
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
    pub folder_id: Option<i64>,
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
         CREATE TABLE IF NOT EXISTS folder (
             id INTEGER PRIMARY KEY,
             name TEXT NOT NULL UNIQUE COLLATE NOCASE
         );
         CREATE TABLE IF NOT EXISTS recipe (
             id INTEGER PRIMARY KEY,
             title TEXT NOT NULL,
             servings INTEGER NOT NULL CHECK (servings >= 1),
             steps TEXT NOT NULL DEFAULT '',
             favorite INTEGER NOT NULL DEFAULT 0,
             folder_id INTEGER REFERENCES folder(id) ON DELETE SET NULL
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
        c.execute(
            "ALTER TABLE ingredient ADD COLUMN allergens TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    // The same for folders: recipes from before they existed are unfiled (folder_id NULL).
    let has_folder: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('recipe') WHERE name = 'folder_id'",
        [],
        |r| r.get(0),
    )?;
    if has_folder == 0 {
        c.execute("ALTER TABLE recipe ADD COLUMN folder_id INTEGER REFERENCES folder(id) ON DELETE SET NULL", [])?;
    }
    c.execute(
        "CREATE INDEX IF NOT EXISTS recipe_folder ON recipe(folder_id)",
        [],
    )?;
    // Nutrition lookups need no key any more: drop one saved by an earlier version so no stale secret stays in the file.
    delete_setting(c, OLD_KEY_SETTING)?;
    Ok(())
}

const OLD_KEY_SETTING: &str = "usda_api_key";

pub fn is_constraint(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// `%q%` pattern for LIKE ... ESCAPE '\' with wildcards in `q` neutralised.
fn like(q: &str) -> String {
    let q = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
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
        folder_id: r.get(5)?,
    })
}

/// Recipes in `scope` whose title contains `q`: favorites first, then alphabetical.
pub fn recipes(c: &Connection, q: &str, scope: Scope) -> Result<Vec<Recipe>> {
    let (clause, folder) = match scope {
        Scope::All => ("", None),
        Scope::Favorites => (" AND favorite = 1", None),
        Scope::Unfiled => (" AND folder_id IS NULL", None),
        Scope::Folder(id) => (" AND folder_id = ?2", Some(id)),
    };
    let mut st = c.prepare(&format!(
        "SELECT id, title, servings, steps, favorite, folder_id FROM recipe
         WHERE title LIKE ?1 ESCAPE '\\'{clause} ORDER BY favorite DESC, title COLLATE NOCASE"
    ))?;
    match folder {
        Some(id) => st.query_map(params![like(q), id], recipe_row)?.collect(),
        None => st.query_map([like(q)], recipe_row)?.collect(),
    }
}

pub fn recipe(c: &Connection, id: i64) -> Result<Option<Recipe>> {
    c.query_row(
        "SELECT id, title, servings, steps, favorite, folder_id FROM recipe WHERE id = ?1",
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
        Ok(Item {
            ingredient: ingredient_row(r)?,
            quantity: r.get(7)?,
            unit: r.get(8)?,
        })
    })?
    .collect()
}

/// Insert (id = None) or replace all fields and ingredient lines of an existing recipe.
pub fn save_recipe(c: &Connection, id: Option<i64>, r: &RecipeInput) -> Result<i64> {
    let tx = c.unchecked_transaction()?;
    let id = match id {
        Some(id) => {
            tx.execute(
                "UPDATE recipe SET title = ?1, servings = ?2, steps = ?3, folder_id = ?4 WHERE id = ?5",
                params![r.title, r.servings, r.steps, r.folder_id, id],
            )?;
            tx.execute("DELETE FROM recipe_ingredient WHERE recipe_id = ?1", [id])?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO recipe (title, servings, steps, folder_id) VALUES (?1, ?2, ?3, ?4)",
                params![r.title, r.servings, r.steps, r.folder_id],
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
    Ok(c.execute(
        "UPDATE recipe SET favorite = 1 - favorite WHERE id = ?1",
        [id],
    )? > 0)
}

/// Moves a recipe into a folder (None = unfiled). Returns false if the recipe does not exist;
/// a folder that does not exist is a constraint error.
pub fn move_recipe(c: &Connection, id: i64, folder_id: Option<i64>) -> Result<bool> {
    Ok(c.execute(
        "UPDATE recipe SET folder_id = ?1 WHERE id = ?2",
        params![folder_id, id],
    )? > 0)
}

/// Copies a recipe (same folder) as "Copy of <title>" (not a favorite). None if it does not exist.
pub fn clone_recipe(c: &Connection, id: i64) -> Result<Option<i64>> {
    let tx = c.unchecked_transaction()?;
    let copied = tx.execute(
        "INSERT INTO recipe (title, servings, steps, folder_id) SELECT 'Copy of ' || title, servings, steps, folder_id FROM recipe WHERE id = ?1",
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

// ---------- folders ----------

/// All folders with their recipe counts, alphabetical.
pub fn folders(c: &Connection) -> Result<Vec<Folder>> {
    c.prepare(
        "SELECT f.id, f.name, COUNT(r.id) FROM folder f LEFT JOIN recipe r ON r.folder_id = f.id
         GROUP BY f.id ORDER BY f.name COLLATE NOCASE",
    )?
    .query_map([], |r| {
        Ok(Folder {
            id: r.get(0)?,
            name: r.get(1)?,
            count: r.get(2)?,
        })
    })?
    .collect()
}

pub fn folder(c: &Connection, id: i64) -> Result<Option<Folder>> {
    c.query_row(
        "SELECT f.id, f.name, (SELECT COUNT(*) FROM recipe WHERE folder_id = f.id) FROM folder f WHERE f.id = ?1",
        [id],
        |r| Ok(Folder { id: r.get(0)?, name: r.get(1)?, count: r.get(2)? }),
    )
    .optional()
}

/// A duplicate name (case-insensitive) is a constraint error.
pub fn create_folder(c: &Connection, name: &str) -> Result<i64> {
    c.execute("INSERT INTO folder (name) VALUES (?1)", [name])?;
    Ok(c.last_insert_rowid())
}

/// Returns false if the folder does not exist; a duplicate name is a constraint error.
pub fn rename_folder(c: &Connection, id: i64, name: &str) -> Result<bool> {
    Ok(c.execute(
        "UPDATE folder SET name = ?1 WHERE id = ?2",
        params![name, id],
    )? > 0)
}

/// Deletes the folder; its recipes become unfiled (ON DELETE SET NULL).
pub fn delete_folder(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM folder WHERE id = ?1", [id])?;
    Ok(())
}

pub fn counts(c: &Connection) -> Result<Counts> {
    c.query_row(
        "SELECT COUNT(*), COALESCE(SUM(favorite), 0), COALESCE(SUM(folder_id IS NULL), 0) FROM recipe",
        [],
        |r| Ok(Counts { all: r.get(0)?, favorites: r.get(1)?, unfiled: r.get(2)? }),
    )
}

pub fn setting(c: &Connection, key: &str) -> Result<Option<String>> {
    c.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
}

pub fn set_setting(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)",
        [key, value],
    )?;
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
        Ingredient {
            id: 0,
            name: "Flour".into(),
            kcal: 364.0,
            protein: 10.0,
            fat: 1.0,
            carbs: 76.0,
            allergens: vec!["gluten"],
        }
    }

    fn cake(ingredient_id: i64) -> RecipeInput {
        RecipeInput {
            title: "Cake".into(),
            servings: 4,
            steps: "Mix\nBake".into(),
            folder_id: None,
            items: vec![(ingredient_id, 200.0, "g".into())],
        }
    }

    #[test]
    fn round_trip() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let got = ingredient(&c, flour_id).unwrap().unwrap();
        assert_eq!(
            got,
            Ingredient {
                id: flour_id,
                ..flour()
            }
        );
        assert!(ingredient(&c, 999).unwrap().is_none());

        // Names are unique.
        assert!(is_constraint(
            &save_ingredient(&c, None, &flour()).unwrap_err()
        ));

        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        let r = recipe(&c, id).unwrap().unwrap();
        assert_eq!(
            (r.title.as_str(), r.servings, r.steps.as_str(), r.favorite),
            ("Cake", 4, "Mix\nBake", false)
        );
        let its = items(&c, id).unwrap();
        assert_eq!(its.len(), 1);
        assert_eq!(
            (
                its[0].quantity,
                its[0].unit.as_str(),
                its[0].ingredient.name.as_str()
            ),
            (200.0, "g", "Flour")
        );

        // Update replaces the ingredient lines.
        let mut upd = cake(flour_id);
        upd.title = "Big cake".into();
        upd.items.clear();
        save_recipe(&c, Some(id), &upd).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().title, "Big cake");
        assert!(items(&c, id).unwrap().is_empty());
        save_recipe(&c, Some(id), &cake(flour_id)).unwrap();

        // Search is case-insensitive and wildcards are literal; favorites sort first.
        assert_eq!(recipes(&c, "CAK", Scope::All).unwrap().len(), 1);
        assert!(recipes(&c, "%", Scope::All).unwrap().is_empty());
        let copy = clone_recipe(&c, id).unwrap().unwrap();
        assert_eq!(recipe(&c, copy).unwrap().unwrap().title, "Copy of Cake");
        assert_eq!(items(&c, copy).unwrap().len(), 1);
        assert!(clone_recipe(&c, 999).unwrap().is_none());
        assert!(toggle_favorite(&c, copy).unwrap());
        assert!(!toggle_favorite(&c, 999).unwrap());
        let titles: Vec<_> = recipes(&c, "", Scope::All)
            .unwrap()
            .into_iter()
            .map(|r| r.title)
            .collect();
        assert_eq!(titles, ["Copy of Cake", "Cake"]);
    }

    #[test]
    fn deleting_ingredient_in_use_is_blocked() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        let copy = clone_recipe(&c, id).unwrap().unwrap();

        assert_eq!(
            delete_ingredient(&c, flour_id).unwrap(),
            ["Cake", "Copy of Cake"]
        );
        assert!(ingredient(&c, flour_id).unwrap().is_some());

        // Deleting recipes cascades to their lines and frees the ingredient.
        delete_recipe(&c, id).unwrap();
        delete_recipe(&c, copy).unwrap();
        let lines: i64 = c
            .query_row("SELECT COUNT(*) FROM recipe_ingredient", [], |r| r.get(0))
            .unwrap();
        assert_eq!(lines, 0);
        assert!(delete_ingredient(&c, flour_id).unwrap().is_empty());
        assert!(ingredient(&c, flour_id).unwrap().is_none());
    }

    #[test]
    fn allergen_keys_are_validated_and_ordered() {
        assert_eq!(
            known_allergens(["milk", "bogus", "gluten", "milk", "", "Gluten"]),
            ["gluten", "milk"]
        );
        assert!(known_allergens([]).is_empty());
        assert_eq!(
            known_allergens(ALLERGENS.iter().rev().map(|(k, _)| *k)).len(),
            14
        );
        // Unknown keys in the database are dropped on read.
        let c = mem();
        c.execute(
            "INSERT INTO ingredient (name, allergens) VALUES ('X', 'milk,bogus,eggs')",
            [],
        )
        .unwrap();
        assert_eq!(ingredients(&c, "X").unwrap()[0].allergens, ["eggs", "milk"]);
    }

    #[test]
    fn allergens_round_trip_and_recipe_union() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let milk = Ingredient {
            name: "Milk".into(),
            allergens: vec!["eggs", "milk"],
            ..flour()
        };
        let milk_id = save_ingredient(&c, None, &milk).unwrap();
        assert_eq!(
            ingredient(&c, milk_id).unwrap().unwrap().allergens,
            ["eggs", "milk"]
        );
        save_ingredient(
            &c,
            Some(milk_id),
            &Ingredient {
                allergens: vec![],
                ..milk.clone()
            },
        )
        .unwrap();
        assert!(
            ingredient(&c, milk_id)
                .unwrap()
                .unwrap()
                .allergens
                .is_empty()
        );
        save_ingredient(&c, Some(milk_id), &milk).unwrap();

        let both = RecipeInput {
            items: vec![(flour_id, 1.0, "g".into()), (milk_id, 1.0, "g".into())],
            ..cake(flour_id)
        };
        let id = save_recipe(&c, None, &both).unwrap();
        assert_eq!(
            recipe_allergens(&items(&c, id).unwrap()),
            ["gluten", "eggs", "milk"]
        );
        assert!(recipe_allergens(&[]).is_empty());
    }

    #[test]
    fn init_removes_the_key_saved_by_earlier_versions() {
        let c = mem();
        set_setting(&c, OLD_KEY_SETTING, "0123456789abcdef").unwrap();
        set_setting(&c, "theme", "dark").unwrap();
        init(&c).unwrap(); // what opening the database does on every start
        assert_eq!(setting(&c, OLD_KEY_SETTING).unwrap(), None);
        assert_eq!(setting(&c, "theme").unwrap().as_deref(), Some("dark"));
        init(&c).unwrap(); // nothing left to delete is fine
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
        save_ingredient(
            &c,
            Some(old[0].id),
            &Ingredient {
                name: "Old rice".into(),
                allergens: vec!["fish"],
                ..flour()
            },
        )
        .unwrap();
        assert_eq!(
            ingredient(&c, old[0].id).unwrap().unwrap().allergens,
            ["fish"]
        );
    }

    #[test]
    fn old_database_gets_folder_column() {
        // A database from before folders: no folder table, no recipe.folder_id.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ingredient (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, kcal REAL NOT NULL DEFAULT 0,
                 protein REAL NOT NULL DEFAULT 0, fat REAL NOT NULL DEFAULT 0, carbs REAL NOT NULL DEFAULT 0, allergens TEXT NOT NULL DEFAULT '');
             CREATE TABLE recipe (id INTEGER PRIMARY KEY, title TEXT NOT NULL, servings INTEGER NOT NULL CHECK (servings >= 1),
                 steps TEXT NOT NULL DEFAULT '', favorite INTEGER NOT NULL DEFAULT 0);
             INSERT INTO recipe (title, servings, favorite) VALUES ('Old soup', 2, 1);",
        )
        .unwrap();
        init(&c).unwrap();
        init(&c).unwrap(); // idempotent
        let old = recipes(&c, "", Scope::All).unwrap();
        assert_eq!(
            (old[0].title.as_str(), old[0].favorite, old[0].folder_id),
            ("Old soup", true, None)
        );
        assert_eq!(
            counts(&c).unwrap(),
            Counts {
                all: 1,
                favorites: 1,
                unfiled: 1
            }
        );

        // The migrated column really is a foreign key with ON DELETE SET NULL.
        let f = create_folder(&c, "Soups").unwrap();
        assert!(move_recipe(&c, old[0].id, Some(f)).unwrap());
        assert_eq!(recipe(&c, old[0].id).unwrap().unwrap().folder_id, Some(f));
        assert!(is_constraint(
            &move_recipe(&c, old[0].id, Some(999)).unwrap_err()
        ));
        delete_folder(&c, f).unwrap();
        assert_eq!(recipe(&c, old[0].id).unwrap().unwrap().folder_id, None);
    }

    #[test]
    fn deleting_folder_unfiles_its_recipes() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let (breakfast, dinners) = (
            create_folder(&c, "Breakfast").unwrap(),
            create_folder(&c, "Dinners").unwrap(),
        );
        let in_folder = |title: &str, folder_id| {
            save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    folder_id,
                    ..cake(flour_id)
                },
            )
            .unwrap()
        };
        let (a, b, d) = (
            in_folder("Pancakes", Some(breakfast)),
            in_folder("Waffles", Some(breakfast)),
            in_folder("Stew", Some(dinners)),
        );
        let loose = in_folder("Toast", None);

        assert_eq!(
            folders(&c).unwrap(),
            [
                Folder {
                    id: breakfast,
                    name: "Breakfast".into(),
                    count: 2
                },
                Folder {
                    id: dinners,
                    name: "Dinners".into(),
                    count: 1
                },
            ]
        );
        assert_eq!(folder(&c, breakfast).unwrap().unwrap().count, 2);
        assert!(folder(&c, 999).unwrap().is_none());

        delete_folder(&c, breakfast).unwrap();
        delete_folder(&c, breakfast).unwrap(); // deleting a missing folder is fine
        for id in [a, b] {
            assert_eq!(
                recipe(&c, id).unwrap().unwrap().folder_id,
                None,
                "recipe {id} survives, unfiled"
            );
        }
        assert_eq!(recipe(&c, d).unwrap().unwrap().folder_id, Some(dinners));
        assert_eq!(recipe(&c, loose).unwrap().unwrap().folder_id, None);
        assert_eq!(
            counts(&c).unwrap(),
            Counts {
                all: 4,
                favorites: 0,
                unfiled: 3
            }
        );
    }

    #[test]
    fn folder_names_are_unique_ignoring_case() {
        let c = mem();
        let id = create_folder(&c, "Baking").unwrap();
        assert!(is_constraint(&create_folder(&c, "baking").unwrap_err()));
        assert!(is_constraint(&create_folder(&c, "BAKING").unwrap_err()));
        let other = create_folder(&c, "Dinners").unwrap();
        assert!(is_constraint(
            &rename_folder(&c, other, "bAkInG").unwrap_err()
        ));
        // Renaming a folder to a different case of its own name is fine.
        assert!(rename_folder(&c, id, "BAKING").unwrap());
        assert_eq!(folder(&c, id).unwrap().unwrap().name, "BAKING");
        assert!(!rename_folder(&c, 999, "x").unwrap());
    }

    #[test]
    fn recipes_by_scope_and_clone_keeps_folder() {
        let c = mem();
        let flour_id = save_ingredient(&c, None, &flour()).unwrap();
        let f = create_folder(&c, "Baking").unwrap();
        let mk = |title: &str, folder_id| {
            save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    folder_id,
                    ..cake(flour_id)
                },
            )
            .unwrap()
        };
        let (bread, cake_id, tea) = (mk("Bread", Some(f)), mk("Cake", Some(f)), mk("Tea", None));
        toggle_favorite(&c, cake_id).unwrap();
        toggle_favorite(&c, tea).unwrap();
        let titles = |q: &str, scope| -> Vec<String> {
            recipes(&c, q, scope)
                .unwrap()
                .into_iter()
                .map(|r| r.title)
                .collect()
        };
        assert_eq!(titles("", Scope::All), ["Cake", "Tea", "Bread"]);
        assert_eq!(titles("", Scope::Favorites), ["Cake", "Tea"]);
        assert_eq!(titles("", Scope::Unfiled), ["Tea"]);
        assert_eq!(titles("", Scope::Folder(f)), ["Cake", "Bread"]);
        assert_eq!(titles("b", Scope::Folder(f)), ["Bread"]);
        assert!(titles("tea", Scope::Folder(f)).is_empty());
        assert!(titles("", Scope::Folder(999)).is_empty());

        let copy = clone_recipe(&c, bread).unwrap().unwrap();
        assert_eq!(recipe(&c, copy).unwrap().unwrap().folder_id, Some(f));
        assert!(move_recipe(&c, copy, None).unwrap());
        assert!(!move_recipe(&c, 999, None).unwrap());
        assert_eq!(
            counts(&c).unwrap(),
            Counts {
                all: 4,
                favorites: 2,
                unfiled: 2
            }
        );
    }
}
