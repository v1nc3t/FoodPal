//! SQLite schema, model structs and queries.

use rusqlite::{Connection, OptionalExtension, Result, Row, params};
use std::path::{Path, PathBuf};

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
    /// Grams in one piece (a recipe line in "pc"); None when not set, so such lines are not counted.
    pub grams_per_piece: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Recipe {
    pub id: i64,
    pub title: String,
    pub servings: i64,
    /// The step blocks in order, each possibly several lines.
    pub steps: Vec<String>,
    pub favorite: bool,
    pub folder_id: Option<i64>,
    pub description: String,
    pub prep_minutes: Option<i64>,
    pub cook_minutes: Option<i64>,
    /// Empty, or an http(s) URL (checked when the recipe is saved).
    pub source_url: String,
    /// Changes whenever the photo does (it is part of the photo's URL); None without a photo.
    pub photo_version: Option<i64>,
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

/// Counts for the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub all: i64,
    pub favorites: i64,
    pub unfiled: i64,
    /// Shopping list items that are not checked off yet.
    pub shopping: i64,
}

/// One ingredient line of a recipe, with the ingredient's nutrition attached.
#[derive(Clone, Debug)]
pub struct Item {
    pub ingredient: Ingredient,
    pub quantity: f64,
    pub unit: String,
    /// "chopped", "at room temperature": shown after the name; empty for none.
    pub note: String,
}

/// An ingredient line as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub ingredient_id: i64,
    pub quantity: f64,
    pub unit: String,
    pub note: String,
}

#[derive(Debug, Default)]
pub struct RecipeInput {
    pub title: String,
    pub servings: i64,
    pub steps: Vec<String>,
    pub folder_id: Option<i64>,
    pub description: String,
    pub prep_minutes: Option<i64>,
    pub cook_minutes: Option<i64>,
    pub source_url: String,
    pub items: Vec<Line>,
}

pub fn open(path: &Path) -> Result<Connection> {
    #[cfg(unix)]
    {
        // A new database file is private from its first byte; keep_private below fixes older ones.
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
    }
    let c = Connection::open(path)?;
    keep_private(path);
    init(&c)?;
    Ok(c)
}

/// The file holds password hashes: only its owner may read it. Tightens a file that others can read (made with the
/// usual umask, or by an older version); a failure (say, a file owned by someone else) leaves it as it is.
fn keep_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
        {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(meta.permissions().mode() & 0o700));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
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
             allergens TEXT NOT NULL DEFAULT '',
             grams_per_piece REAL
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
             folder_id INTEGER REFERENCES folder(id) ON DELETE SET NULL,
             description TEXT NOT NULL DEFAULT '',
             prep_minutes INTEGER,
             cook_minutes INTEGER,
             source_url TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS recipe_ingredient (
             recipe_id INTEGER NOT NULL REFERENCES recipe(id) ON DELETE CASCADE,
             ingredient_id INTEGER NOT NULL REFERENCES ingredient(id) ON DELETE RESTRICT,
             quantity REAL NOT NULL,
             unit TEXT NOT NULL,
             position INTEGER NOT NULL,
             note TEXT NOT NULL DEFAULT ''
         );
         CREATE TABLE IF NOT EXISTS recipe_photo (
             recipe_id INTEGER PRIMARY KEY REFERENCES recipe(id) ON DELETE CASCADE,
             mime TEXT NOT NULL,
             data BLOB NOT NULL,
             version INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS shopping_item (
             id INTEGER PRIMARY KEY,
             ingredient_id INTEGER REFERENCES ingredient(id) ON DELETE SET NULL,
             name TEXT NOT NULL,
             quantity REAL,
             unit TEXT,
             checked INTEGER NOT NULL DEFAULT 0,
             position INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS account (
             id INTEGER PRIMARY KEY,
             username TEXT NOT NULL UNIQUE COLLATE NOCASE,
             password_hash TEXT NOT NULL,
             admin INTEGER NOT NULL DEFAULT 0,
             created TEXT NOT NULL DEFAULT (datetime('now'))
         );
         CREATE TABLE IF NOT EXISTS session (
             token_hash TEXT PRIMARY KEY,
             account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             expires INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS session_account ON session(account_id);
         CREATE TABLE IF NOT EXISTS account_setting (
             account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
             key TEXT NOT NULL,
             value TEXT NOT NULL,
             PRIMARY KEY (account_id, key)
         );",
    )?;
    // Databases from before a column existed keep their old table (CREATE IF NOT EXISTS), so add what is missing.
    // Allergens, then folders: recipes from before they existed are unfiled (folder_id NULL).
    add_column(c, "ingredient", "allergens", "TEXT NOT NULL DEFAULT ''")?;
    add_column(c, "recipe", "folder_id", "INTEGER REFERENCES folder(id) ON DELETE SET NULL")?;
    // Recipe details, ingredient notes and piece weights.
    add_column(c, "recipe", "description", "TEXT NOT NULL DEFAULT ''")?;
    add_column(c, "recipe", "prep_minutes", "INTEGER")?;
    add_column(c, "recipe", "cook_minutes", "INTEGER")?;
    add_column(c, "recipe", "source_url", "TEXT NOT NULL DEFAULT ''")?;
    add_column(c, "recipe_ingredient", "note", "TEXT NOT NULL DEFAULT ''")?;
    add_column(c, "ingredient", "grams_per_piece", "REAL")?;
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS recipe_folder ON recipe(folder_id);
         CREATE INDEX IF NOT EXISTS recipe_line_recipe ON recipe_ingredient(recipe_id);
         CREATE INDEX IF NOT EXISTS shopping_ingredient ON shopping_item(ingredient_id);",
    )?;
    migrate_steps(c)?;
    // Nutrition lookups need no key any more: drop one saved by an earlier version so no stale secret stays in the file.
    delete_setting(c, OLD_KEY_SETTING)?;
    Ok(())
}

/// Adds `column` to `table` unless the table already has it. Idempotent, so it can run on every start.
fn add_column(c: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let has: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2",
        [table, column],
        |r| r.get(0),
    )?;
    if has == 0 {
        // The names are literals in `init`, never user input.
        c.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
            [],
        )?;
    }
    Ok(())
}

/// Steps used to be one text column with a step per line. The first start that finds no `recipe_step` table makes each
/// line a row, in one transaction (a failure leaves the old layout as it was, to be tried again).
fn migrate_steps(c: &Connection) -> Result<()> {
    let made: i64 = c.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'recipe_step'",
        [],
        |r| r.get(0),
    )?;
    if made > 0 {
        return Ok(());
    }
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(
        "CREATE TABLE recipe_step (
             id INTEGER PRIMARY KEY,
             recipe_id INTEGER NOT NULL REFERENCES recipe(id) ON DELETE CASCADE,
             position INTEGER NOT NULL,
             body TEXT NOT NULL
         );
         CREATE INDEX recipe_step_recipe ON recipe_step(recipe_id, position);",
    )?;
    // `recipe.steps` is legacy: kept, and never written again, so a downgrade still shows the old steps.
    let old: Vec<(i64, String)> = tx
        .prepare("SELECT id, steps FROM recipe ORDER BY id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_>>()?;
    for (id, text) in old {
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        for (pos, line) in lines.enumerate() {
            tx.execute(
                "INSERT INTO recipe_step (recipe_id, position, body) VALUES (?1, ?2, ?3)",
                params![id, pos as i64, line],
            )?;
        }
    }
    tx.commit()
}

const OLD_KEY_SETTING: &str = "usda_api_key";

pub fn is_constraint(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// `%q%` pattern for LIKE ... ESCAPE '\' with wildcards in `q` neutralised.
/// Searches use at most this many characters: SQLite refuses very long LIKE patterns ("pattern too complex").
pub const SEARCH_MAX: usize = 200;

fn like(q: &str) -> String {
    let q: String = q.chars().take(SEARCH_MAX).collect();
    let q = q
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{q}%")
}

const INGREDIENT_COLS: &str = "i.id, i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens, i.grams_per_piece";

fn ingredient_row(r: &Row) -> Result<Ingredient> {
    Ok(Ingredient {
        id: r.get(0)?,
        name: r.get(1)?,
        kcal: r.get(2)?,
        protein: r.get(3)?,
        fat: r.get(4)?,
        carbs: r.get(5)?,
        allergens: known_allergens(r.get::<_, String>(6)?.split(',')),
        grams_per_piece: r.get(7)?,
    })
}

pub fn ingredients(c: &Connection, q: &str) -> Result<Vec<Ingredient>> {
    c.prepare(&format!(
        "SELECT {INGREDIENT_COLS} FROM ingredient i
         WHERE i.name LIKE ?1 ESCAPE '\\' ORDER BY i.name COLLATE NOCASE"
    ))?
    .query_map([like(q)], ingredient_row)?
    .collect()
}

pub fn ingredient(c: &Connection, id: i64) -> Result<Option<Ingredient>> {
    c.query_row(
        &format!("SELECT {INGREDIENT_COLS} FROM ingredient i WHERE i.id = ?1"),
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
                "UPDATE ingredient SET name = ?1, kcal = ?2, protein = ?3, fat = ?4, carbs = ?5, allergens = ?6, grams_per_piece = ?7 WHERE id = ?8",
                params![i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens.join(","), i.grams_per_piece, id],
            )?;
            Ok(id)
        }
        None => {
            c.execute(
                "INSERT INTO ingredient (name, kcal, protein, fat, carbs, allergens, grams_per_piece) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![i.name, i.kcal, i.protein, i.fat, i.carbs, i.allergens.join(","), i.grams_per_piece],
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
/// Shopping list items keep their name (ON DELETE SET NULL).
pub fn delete_ingredient(c: &Connection, id: i64) -> Result<Vec<String>> {
    match c.execute("DELETE FROM ingredient WHERE id = ?1", [id]) {
        Err(e) if is_constraint(&e) => recipes_using(c, id),
        r => r.map(|_| Vec::new()),
    }
}

/// Columns of a recipe row, table aliased `r`; the photo's version comes from the photo table.
const RECIPE_COLS: &str = "r.id, r.title, r.servings, r.favorite, r.folder_id, r.description, r.prep_minutes, r.cook_minutes, r.source_url,
    (SELECT p.version FROM recipe_photo p WHERE p.recipe_id = r.id)";

fn recipe_row(r: &Row) -> Result<Recipe> {
    Ok(Recipe {
        id: r.get(0)?,
        title: r.get(1)?,
        servings: r.get(2)?,
        steps: Vec::new(), // filled in by `with_steps`
        favorite: r.get(3)?,
        folder_id: r.get(4)?,
        description: r.get(5)?,
        prep_minutes: r.get(6)?,
        cook_minutes: r.get(7)?,
        source_url: r.get(8)?,
        photo_version: r.get(9)?,
    })
}

/// The recipe with its step blocks loaded, in order.
fn with_steps(c: &Connection, mut r: Recipe) -> Result<Recipe> {
    r.steps = c
        .prepare("SELECT body FROM recipe_step WHERE recipe_id = ?1 ORDER BY position")?
        .query_map([r.id], |row| row.get(0))?
        .collect::<Result<_>>()?;
    Ok(r)
}

/// Recipes in `scope` whose title, description or any ingredient name contains `q`: favorites first, then alphabetical.
pub fn recipes(c: &Connection, q: &str, scope: Scope) -> Result<Vec<Recipe>> {
    let (clause, folder) = match scope {
        Scope::All => ("", None),
        Scope::Favorites => (" AND r.favorite = 1", None),
        Scope::Unfiled => (" AND r.folder_id IS NULL", None),
        Scope::Folder(id) => (" AND r.folder_id = ?2", Some(id)),
    };
    let mut st = c.prepare(&format!(
        "SELECT {RECIPE_COLS} FROM recipe r
         WHERE (r.title LIKE ?1 ESCAPE '\\' OR r.description LIKE ?1 ESCAPE '\\' OR EXISTS (
                SELECT 1 FROM recipe_ingredient ri JOIN ingredient i ON i.id = ri.ingredient_id
                WHERE ri.recipe_id = r.id AND i.name LIKE ?1 ESCAPE '\\')){clause}
         ORDER BY r.favorite DESC, r.title COLLATE NOCASE"
    ))?;
    let found: Vec<Recipe> = match folder {
        Some(id) => st.query_map(params![like(q), id], recipe_row)?.collect::<Result<_>>()?,
        None => st.query_map([like(q)], recipe_row)?.collect::<Result<_>>()?,
    };
    found.into_iter().map(|r| with_steps(c, r)).collect()
}

pub fn recipe(c: &Connection, id: i64) -> Result<Option<Recipe>> {
    c.query_row(
        &format!("SELECT {RECIPE_COLS} FROM recipe r WHERE r.id = ?1"),
        [id],
        recipe_row,
    )
    .optional()?
    .map(|r| with_steps(c, r))
    .transpose()
}

pub fn items(c: &Connection, recipe_id: i64) -> Result<Vec<Item>> {
    c.prepare(&format!(
        "SELECT {INGREDIENT_COLS}, ri.quantity, ri.unit, ri.note
         FROM recipe_ingredient ri JOIN ingredient i ON i.id = ri.ingredient_id
         WHERE ri.recipe_id = ?1 ORDER BY ri.position"
    ))?
    .query_map([recipe_id], |r| {
        Ok(Item {
            ingredient: ingredient_row(r)?,
            quantity: r.get(8)?,
            unit: r.get(9)?,
            note: r.get(10)?,
        })
    })?
    .collect()
}

/// Insert (id = None) or replace all fields, ingredient lines and steps of an existing recipe. The photo is left alone.
pub fn save_recipe(c: &Connection, id: Option<i64>, r: &RecipeInput) -> Result<i64> {
    let tx = c.unchecked_transaction()?;
    let id = match id {
        Some(id) => {
            tx.execute(
                "UPDATE recipe SET title = ?1, servings = ?2, folder_id = ?3,
                     description = ?4, prep_minutes = ?5, cook_minutes = ?6, source_url = ?7 WHERE id = ?8",
                params![r.title, r.servings, r.folder_id, r.description, r.prep_minutes, r.cook_minutes, r.source_url, id],
            )?;
            tx.execute("DELETE FROM recipe_ingredient WHERE recipe_id = ?1", [id])?;
            tx.execute("DELETE FROM recipe_step WHERE recipe_id = ?1", [id])?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO recipe (title, servings, folder_id, description, prep_minutes, cook_minutes, source_url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![r.title, r.servings, r.folder_id, r.description, r.prep_minutes, r.cook_minutes, r.source_url],
            )?;
            tx.last_insert_rowid()
        }
    };
    for (pos, l) in r.items.iter().enumerate() {
        tx.execute(
            "INSERT INTO recipe_ingredient (recipe_id, ingredient_id, quantity, unit, position, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, l.ingredient_id, l.quantity, l.unit, pos as i64, l.note],
        )?;
    }
    for (pos, body) in r.steps.iter().enumerate() {
        tx.execute(
            "INSERT INTO recipe_step (recipe_id, position, body) VALUES (?1, ?2, ?3)",
            params![id, pos as i64, body],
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

/// Copies a recipe (same folder, details, notes, steps and photo) as "Copy of <title>" (not a favorite). None if it does not exist.
pub fn clone_recipe(c: &Connection, id: i64) -> Result<Option<i64>> {
    let tx = c.unchecked_transaction()?;
    let copied = tx.execute(
        "INSERT INTO recipe (title, servings, folder_id, description, prep_minutes, cook_minutes, source_url)
         SELECT 'Copy of ' || title, servings, folder_id, description, prep_minutes, cook_minutes, source_url FROM recipe WHERE id = ?1",
        [id],
    )?;
    if copied == 0 {
        return Ok(None);
    }
    let new_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO recipe_ingredient (recipe_id, ingredient_id, quantity, unit, position, note)
         SELECT ?1, ingredient_id, quantity, unit, position, note FROM recipe_ingredient WHERE recipe_id = ?2",
        [new_id, id],
    )?;
    tx.execute(
        "INSERT INTO recipe_step (recipe_id, position, body) SELECT ?1, position, body FROM recipe_step WHERE recipe_id = ?2",
        [new_id, id],
    )?;
    tx.execute(
        &format!("INSERT INTO recipe_photo (recipe_id, mime, data, version) SELECT ?1, mime, data, {NEW_VERSION} FROM recipe_photo WHERE recipe_id = ?2"),
        [new_id, id],
    )?;
    tx.commit()?;
    Ok(Some(new_id))
}

// ---------- photos ----------

/// SQL for the version of a photo being written: the clock, but always above the version the photo has now (`version` is the
/// existing row's, or 0), so a replaced photo never reuses a URL that a browser has cached for a year.
const NEW_VERSION: &str = "MAX(CAST(strftime('%s', 'now') AS INTEGER), COALESCE(version, 0) + 1)";

/// The stored photo's (mime type, bytes).
pub fn photo(c: &Connection, recipe_id: i64) -> Result<Option<(String, Vec<u8>)>> {
    c.query_row(
        "SELECT mime, data FROM recipe_photo WHERE recipe_id = ?1",
        [recipe_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// Stores or replaces the recipe's photo. Returns false if the recipe does not exist.
pub fn set_photo(c: &Connection, recipe_id: i64, mime: &str, data: &[u8]) -> Result<bool> {
    let tx = c.unchecked_transaction()?;
    let exists = tx
        .query_row("SELECT 1 FROM recipe WHERE id = ?1", [recipe_id], |_| Ok(()))
        .optional()?
        .is_some();
    if !exists {
        return Ok(false);
    }
    let old: i64 = tx
        .query_row(
            "SELECT version FROM recipe_photo WHERE recipe_id = ?1",
            [recipe_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    tx.execute(
        "INSERT INTO recipe_photo (recipe_id, mime, data, version)
         VALUES (?1, ?2, ?3, MAX(CAST(strftime('%s', 'now') AS INTEGER), ?4 + 1))
         ON CONFLICT(recipe_id) DO UPDATE SET mime = excluded.mime, data = excluded.data, version = excluded.version",
        params![recipe_id, mime, data, old],
    )?;
    tx.commit()?;
    Ok(true)
}

pub fn delete_photo(c: &Connection, recipe_id: i64) -> Result<()> {
    c.execute("DELETE FROM recipe_photo WHERE recipe_id = ?1", [recipe_id])?;
    Ok(())
}

// ---------- shopping list ----------

/// One entry of the shopping list. `name` is a copy taken when the item was added, so the item outlives its ingredient.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopItem {
    pub id: i64,
    pub ingredient_id: Option<i64>,
    pub name: String,
    /// None for items typed in by hand. Stored in g or ml where the unit is a mass or a volume, see `shopping`.
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub checked: bool,
    pub position: i64,
}

/// What a recipe asks for, already scaled to the servings being shopped for.
pub struct ShopLine {
    pub ingredient_id: i64,
    pub name: String,
    pub quantity: f64,
    pub unit: String,
}

/// All items, open ones first, each group in the order they were added.
pub fn shopping_items(c: &Connection) -> Result<Vec<ShopItem>> {
    c.prepare(
        "SELECT id, ingredient_id, name, quantity, unit, checked, position FROM shopping_item
         ORDER BY checked, position, id",
    )?
    .query_map([], |r| {
        Ok(ShopItem {
            id: r.get(0)?,
            ingredient_id: r.get(1)?,
            name: r.get(2)?,
            quantity: r.get(3)?,
            unit: r.get(4)?,
            checked: r.get(5)?,
            position: r.get(6)?,
        })
    })?
    .collect()
}

fn next_position(c: &Connection) -> Result<i64> {
    c.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM shopping_item",
        [],
        |r| r.get(0),
    )
}

/// Adds the lines to the list. A line joins an open (unchecked) item of the same ingredient when the units can be added up
/// (see `shopping::to_base`); otherwise it becomes a new item. Checked items are never touched: they are already bought.
pub fn add_to_shopping(c: &Connection, lines: &[ShopLine]) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    for l in lines {
        let (quantity, unit) = crate::shopping::to_base(l.quantity, &l.unit);
        let open: Option<i64> = tx
            .query_row(
                "SELECT id FROM shopping_item WHERE ingredient_id = ?1 AND unit = ?2 AND checked = 0 ORDER BY position LIMIT 1",
                params![l.ingredient_id, unit],
                |r| r.get(0),
            )
            .optional()?;
        match open {
            Some(id) => {
                tx.execute(
                    "UPDATE shopping_item SET quantity = COALESCE(quantity, 0) + ?1 WHERE id = ?2",
                    params![quantity, id],
                )?;
            }
            None => {
                tx.execute(
                    "INSERT INTO shopping_item (ingredient_id, name, quantity, unit, position) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![l.ingredient_id, l.name, quantity, unit, next_position(&tx)?],
                )?;
            }
        }
    }
    tx.commit()
}

/// An item typed in by hand: no ingredient, no quantity.
pub fn add_custom_shopping_item(c: &Connection, name: &str) -> Result<i64> {
    c.execute(
        "INSERT INTO shopping_item (name, position) VALUES (?1, ?2)",
        params![name, next_position(c)?],
    )?;
    Ok(c.last_insert_rowid())
}

/// Returns false if there is no such item.
pub fn set_shopping_checked(c: &Connection, id: i64, checked: bool) -> Result<bool> {
    Ok(c.execute(
        "UPDATE shopping_item SET checked = ?1 WHERE id = ?2",
        params![checked, id],
    )? > 0)
}

pub fn delete_shopping_item(c: &Connection, id: i64) -> Result<()> {
    c.execute("DELETE FROM shopping_item WHERE id = ?1", [id])?;
    Ok(())
}

pub fn clear_shopping(c: &Connection, only_checked: bool) -> Result<()> {
    c.execute(
        if only_checked {
            "DELETE FROM shopping_item WHERE checked = 1"
        } else {
            "DELETE FROM shopping_item"
        },
        [],
    )?;
    Ok(())
}

// ---------- backup ----------

/// A consistent copy of the whole database in a private temp directory. Dropping it deletes the directory,
/// so the copy goes away on the success path, on an error and when the response is cancelled.
pub struct Snapshot {
    dir: PathBuf,
    pub path: PathBuf,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `VACUUM INTO` a new file: unlike copying the file it is consistent even while the database is being written to.
pub fn snapshot(c: &Connection) -> std::io::Result<Snapshot> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "foodpal-backup-{}-{nanos}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700); // the copy holds everything: only this user may look
    builder.create(&dir)?;
    let snap = Snapshot { path: dir.join("foodpal-backup.db"), dir };
    vacuum_into(c, &snap.path)?;
    // Restoring a backup must not bring back sessions that were ended after it was made.
    let copy = Connection::open(&snap.path).map_err(std::io::Error::other)?;
    copy.execute("DELETE FROM session", []).map_err(std::io::Error::other)?;
    Ok(snap)
}

/// `VACUUM INTO` a file that does not exist yet.
fn vacuum_into(c: &Connection, path: &Path) -> std::io::Result<()> {
    let path = path.to_str().ok_or_else(|| std::io::Error::other("path is not UTF-8"))?;
    c.execute("VACUUM INTO ?1", [path]).map_err(std::io::Error::other)?;
    Ok(())
}

/// Copies the database file `from` to the new file `to`. `from` is opened read-only and never changed.
pub fn copy_database(from: &Path, to: &Path) -> std::io::Result<()> {
    let c = Connection::open_with_flags(from, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(std::io::Error::other)?;
    vacuum_into(&c, to)
}

/// Today's date (UTC) as "YYYY-MM-DD", for the backup's file name.
pub fn today(c: &Connection) -> Result<String> {
    c.query_row("SELECT date('now')", [], |r| r.get(0))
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
        "SELECT COUNT(*), COALESCE(SUM(favorite), 0), COALESCE(SUM(folder_id IS NULL), 0),
                (SELECT COUNT(*) FROM shopping_item WHERE checked = 0) FROM recipe",
        [],
        |r| {
            Ok(Counts {
                all: r.get(0)?,
                favorites: r.get(1)?,
                unfiled: r.get(2)?,
                shopping: r.get(3)?,
            })
        },
    )
}

// Shared settings are only written by versions from before accounts (and tests); they are read through `account_setting`.
#[cfg(test)]
pub fn setting(c: &Connection, key: &str) -> Result<Option<String>> {
    c.query_row("SELECT value FROM setting WHERE key = ?1", [key], |r| {
        r.get(0)
    })
    .optional()
}

#[cfg(test)]
pub fn set_setting(c: &Connection, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO setting (key, value) VALUES (?1, ?2)",
        [key, value],
    )?;
    Ok(())
}

/// One person's setting, else the shared one (what everybody had before there were accounts). `None`: the shared one.
pub fn account_setting(c: &Connection, account: Option<i64>, key: &str) -> Result<Option<String>> {
    c.query_row(
        "SELECT COALESCE((SELECT value FROM account_setting WHERE account_id = ?1 AND key = ?2),
                         (SELECT value FROM setting WHERE key = ?2))",
        params![account, key],
        |r| r.get(0),
    )
}

pub fn set_account_setting(c: &Connection, account: i64, key: &str, value: &str) -> Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO account_setting (account_id, key, value) VALUES (?1, ?2, ?3)",
        params![account, key, value],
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
            grams_per_piece: None,
        }
    }

    fn line(ingredient_id: i64, quantity: f64, unit: &str) -> Line {
        Line {
            ingredient_id,
            quantity,
            unit: unit.into(),
            note: String::new(),
        }
    }

    fn cake(ingredient_id: i64) -> RecipeInput {
        RecipeInput {
            title: "Cake".into(),
            servings: 4,
            steps: vec!["Mix".into(), "Bake".into()],
            items: vec![line(ingredient_id, 200.0, "g")],
            ..Default::default()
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
            (r.title.as_str(), r.servings, r.favorite),
            ("Cake", 4, false)
        );
        assert_eq!(r.steps, ["Mix", "Bake"]);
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
            items: vec![line(flour_id, 1.0, "g"), line(milk_id, 1.0, "g")],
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
                unfiled: 1,
                shopping: 0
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
                unfiled: 3,
                shopping: 0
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
                unfiled: 2,
                shopping: 0
            }
        );
    }

    fn ingredient_named(c: &Connection, name: &str) -> i64 {
        save_ingredient(
            c,
            None,
            &Ingredient {
                name: name.into(),
                ..flour()
            },
        )
        .unwrap()
    }

    fn table_columns(c: &Connection, table: &str) -> Vec<String> {
        c.prepare("SELECT name FROM pragma_table_info(?1)")
            .unwrap()
            .query_map([table], |r| r.get(0))
            .unwrap()
            .collect::<Result<_>>()
            .unwrap()
    }

    #[test]
    fn old_database_gets_detail_note_and_piece_columns() {
        // The schema of the version with folders but without details, notes, piece weights, photos and the shopping list.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ingredient (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, kcal REAL NOT NULL DEFAULT 0,
                 protein REAL NOT NULL DEFAULT 0, fat REAL NOT NULL DEFAULT 0, carbs REAL NOT NULL DEFAULT 0, allergens TEXT NOT NULL DEFAULT '');
             CREATE TABLE folder (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE);
             CREATE TABLE recipe (id INTEGER PRIMARY KEY, title TEXT NOT NULL, servings INTEGER NOT NULL CHECK (servings >= 1),
                 steps TEXT NOT NULL DEFAULT '', favorite INTEGER NOT NULL DEFAULT 0, folder_id INTEGER REFERENCES folder(id) ON DELETE SET NULL);
             CREATE TABLE recipe_ingredient (recipe_id INTEGER NOT NULL REFERENCES recipe(id) ON DELETE CASCADE,
                 ingredient_id INTEGER NOT NULL REFERENCES ingredient(id) ON DELETE RESTRICT, quantity REAL NOT NULL, unit TEXT NOT NULL, position INTEGER NOT NULL);
             CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO ingredient (name, kcal) VALUES ('Old egg', 143);
             INSERT INTO recipe (title, servings, steps) VALUES ('Old omelette', 2, 'Whisk');
             INSERT INTO recipe_ingredient VALUES (1, 1, 3, 'pc', 0);",
        )
        .unwrap();
        init(&c).unwrap();
        init(&c).unwrap(); // idempotent

        for (table, column) in [
            ("recipe", "description"),
            ("recipe", "prep_minutes"),
            ("recipe", "cook_minutes"),
            ("recipe", "source_url"),
            ("recipe_ingredient", "note"),
            ("ingredient", "grams_per_piece"),
        ] {
            let n = table_columns(&c, table).iter().filter(|x| *x == column).count();
            assert_eq!(n, 1, "{table}.{column}");
        }
        // Old rows keep their data and get the defaults.
        let r = recipe(&c, 1).unwrap().unwrap();
        assert_eq!((r.title.as_str(), r.description.as_str()), ("Old omelette", ""));
        assert_eq!(r.steps, ["Whisk"]);
        assert_eq!((r.prep_minutes, r.cook_minutes, r.photo_version), (None, None, None));
        assert_eq!(r.source_url, "");
        let its = items(&c, 1).unwrap();
        assert_eq!((its[0].quantity, its[0].unit.as_str(), its[0].note.as_str()), (3.0, "pc", ""));
        assert_eq!(its[0].ingredient.grams_per_piece, None);
        assert_eq!(counts(&c).unwrap().shopping, 0);
        // The migrated tables take the new fields, and the new tables work.
        c.execute("UPDATE ingredient SET grams_per_piece = 50 WHERE id = 1", []).unwrap();
        assert_eq!(ingredient(&c, 1).unwrap().unwrap().grams_per_piece, Some(50.0));
        assert!(set_photo(&c, 1, "image/png", b"x").unwrap());
        add_custom_shopping_item(&c, "Salt").unwrap();
        assert_eq!(shopping_items(&c).unwrap().len(), 1);
    }

    #[test]
    fn recipe_details_and_notes_round_trip() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let input = RecipeInput {
            description: "A plain cake.\nGood with tea.".into(),
            prep_minutes: Some(15),
            cook_minutes: Some(45),
            source_url: "https://example.com/cake".into(),
            items: vec![Line {
                note: "sifted".into(),
                ..line(flour_id, 200.0, "g")
            }],
            ..cake(flour_id)
        };
        let id = save_recipe(&c, None, &input).unwrap();
        let r = recipe(&c, id).unwrap().unwrap();
        assert_eq!(r.description, "A plain cake.\nGood with tea.");
        assert_eq!((r.prep_minutes, r.cook_minutes), (Some(15), Some(45)));
        assert_eq!(r.source_url, "https://example.com/cake");
        assert_eq!(items(&c, id).unwrap()[0].note, "sifted");

        // Saving again replaces the details and can clear them.
        let cleared = RecipeInput { items: vec![line(flour_id, 1.0, "g")], ..cake(flour_id) };
        save_recipe(&c, Some(id), &cleared).unwrap();
        let r = recipe(&c, id).unwrap().unwrap();
        assert_eq!((r.description.as_str(), r.prep_minutes, r.cook_minutes, r.source_url.as_str()), ("", None, None, ""));
        assert_eq!(items(&c, id).unwrap()[0].note, "");
    }

    #[test]
    fn recipe_search_matches_title_description_and_ingredient_names() {
        let c = mem();
        let (egg, milk) = (ingredient_named(&c, "Free-range Eggs"), ingredient_named(&c, "Oat milk"));
        let mk = |title: &str, description: &str, ids: &[i64]| {
            save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    description: description.into(),
                    items: ids.iter().map(|id| line(*id, 1.0, "pc")).collect(),
                    ..cake(egg)
                },
            )
            .unwrap()
        };
        mk("Omelette", "Quick breakfast", &[egg]);
        mk("Porridge", "Warm and creamy", &[milk]);
        mk("Pudding", "Uses EGGS and milk", &[]);
        mk("Empty", "", &[]);
        let found = |q: &str| -> Vec<String> {
            recipes(&c, q, Scope::All).unwrap().into_iter().map(|r| r.title).collect()
        };
        assert_eq!(found("egg"), ["Omelette", "Pudding"]); // ingredient name, then description (case-insensitive)
        assert_eq!(found("OAT"), ["Porridge"]);
        assert_eq!(found("creamy"), ["Porridge"]);
        assert_eq!(found("porr"), ["Porridge"]);
        assert_eq!(found("").len(), 4);
        assert!(found("%").is_empty(), "wildcards stay literal");
        assert!(found("_").is_empty());
        assert!(found("salmon").is_empty());
        // Still limited by the scope, and a recipe using the ingredient twice is listed once.
        mk("Double", "", &[egg, egg]);
        assert_eq!(found("eggs"), ["Double", "Omelette", "Pudding"]);
        let f = create_folder(&c, "Eggs").unwrap();
        assert!(recipes(&c, "egg", Scope::Folder(f)).unwrap().is_empty());
    }

    #[test]
    fn photos_replace_delete_and_cascade() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().photo_version, None);
        assert!(photo(&c, id).unwrap().is_none());
        assert!(!set_photo(&c, 999, "image/png", b"x").unwrap(), "no recipe, no photo");

        assert!(set_photo(&c, id, "image/png", b"one").unwrap());
        let v1 = recipe(&c, id).unwrap().unwrap().photo_version.unwrap();
        assert_eq!(photo(&c, id).unwrap(), Some(("image/png".to_string(), b"one".to_vec())));
        assert!(set_photo(&c, id, "image/jpeg", b"two").unwrap());
        let v2 = recipe(&c, id).unwrap().unwrap().photo_version.unwrap();
        assert!(v2 > v1, "{v2} > {v1}: a changed photo gets a new URL");
        assert_eq!(photo(&c, id).unwrap(), Some(("image/jpeg".to_string(), b"two".to_vec())));
        // Saving the recipe does not touch the photo.
        save_recipe(&c, Some(id), &cake(flour_id)).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().photo_version, Some(v2));
        // Removing it is idempotent, and a photo added afterwards is a fresh row with a time-based version.
        delete_photo(&c, id).unwrap();
        delete_photo(&c, id).unwrap();
        assert!(photo(&c, id).unwrap().is_none());
        assert!(set_photo(&c, id, "image/webp", b"three").unwrap());
        assert!(recipe(&c, id).unwrap().unwrap().photo_version.unwrap() > 0);

        delete_recipe(&c, id).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM recipe_photo", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "the photo goes with the recipe");
    }

    #[test]
    fn clone_copies_details_notes_and_photo() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let id = save_recipe(
            &c,
            None,
            &RecipeInput {
                description: "Moist.".into(),
                prep_minutes: Some(10),
                cook_minutes: None,
                source_url: "http://example.org/x".into(),
                items: vec![Line { note: "sifted".into(), ..line(flour_id, 5.0, "g") }],
                ..cake(flour_id)
            },
        )
        .unwrap();
        set_photo(&c, id, "image/png", b"png bytes").unwrap();
        let copy = clone_recipe(&c, id).unwrap().unwrap();
        let (a, b) = (recipe(&c, id).unwrap().unwrap(), recipe(&c, copy).unwrap().unwrap());
        assert_eq!(b.title, "Copy of Cake");
        assert_eq!(
            (b.description.as_str(), b.prep_minutes, b.cook_minutes, b.source_url.as_str()),
            ("Moist.", Some(10), None, "http://example.org/x")
        );
        assert_eq!(items(&c, copy).unwrap()[0].note, "sifted");
        assert_eq!(photo(&c, copy).unwrap(), Some(("image/png".to_string(), b"png bytes".to_vec())));
        assert!(b.photo_version.is_some());
        // The two photos are independent from now on.
        set_photo(&c, copy, "image/png", b"other").unwrap();
        assert_eq!(photo(&c, id).unwrap().unwrap().1, b"png bytes");
        assert_eq!(a.photo_version, recipe(&c, id).unwrap().unwrap().photo_version);
        // A recipe without a photo clones without one.
        delete_photo(&c, id).unwrap();
        let bare = clone_recipe(&c, id).unwrap().unwrap();
        assert!(photo(&c, bare).unwrap().is_none());
    }

    #[test]
    fn old_database_gets_its_step_lines_as_rows_once() {
        // The schema before step blocks: `steps` is one text with a step per line.
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE recipe (id INTEGER PRIMARY KEY, title TEXT NOT NULL, servings INTEGER NOT NULL CHECK (servings >= 1),
                 steps TEXT NOT NULL DEFAULT '', favorite INTEGER NOT NULL DEFAULT 0);
             INSERT INTO recipe (title, servings, steps) VALUES ('Omelette', 2, 'Whisk\nFry');
             INSERT INTO recipe (title, servings, steps) VALUES ('Toast', 1, '  Slice \r\n\n\n Toast  \n');
             INSERT INTO recipe (title, servings, steps) VALUES ('Water', 1, '');",
        )
        .unwrap();
        init(&c).unwrap();
        let steps = |id| recipe(&c, id).unwrap().unwrap().steps;
        assert_eq!(steps(1), ["Whisk", "Fry"], "one line, one step, in order");
        assert_eq!(steps(2), ["Slice", "Toast"], "trimmed, blank lines dropped");
        assert!(steps(3).is_empty());
        // Starting again must not copy them a second time, not even after the new layout has been edited.
        init(&c).unwrap();
        assert_eq!(steps(1), ["Whisk", "Fry"]);
        let rows: i64 = c.query_row("SELECT COUNT(*) FROM recipe_step", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 4);
        c.execute("DELETE FROM recipe_step WHERE recipe_id = 1", []).unwrap();
        init(&c).unwrap();
        assert!(steps(1).is_empty(), "a deleted step does not come back from the legacy column");
        // The old column stays as it was.
        let legacy: String = c.query_row("SELECT steps FROM recipe WHERE id = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(legacy, "Whisk\nFry");
    }

    #[test]
    fn steps_round_trip_in_order_with_several_lines() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let steps: Vec<String> = ["Mix the {Flour}\nand stir", "Rest", "Bake\n\nuntil golden"].map(String::from).into();
        let id = save_recipe(&c, None, &RecipeInput { steps: steps.clone(), ..cake(flour_id) }).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().steps, steps);
        assert_eq!(recipes(&c, "", Scope::All).unwrap()[0].steps, steps, "lists carry the steps too");

        // Saving again replaces them (new order, fewer, none) and never touches the legacy column.
        let reordered: Vec<String> = vec![steps[2].clone(), steps[0].clone()];
        save_recipe(&c, Some(id), &RecipeInput { steps: reordered.clone(), ..cake(flour_id) }).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().steps, reordered);
        save_recipe(&c, Some(id), &RecipeInput { steps: vec![], ..cake(flour_id) }).unwrap();
        assert!(recipe(&c, id).unwrap().unwrap().steps.is_empty());
        let legacy: String = c.query_row("SELECT steps FROM recipe WHERE id = ?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(legacy, "");
    }

    #[test]
    fn clone_copies_steps_and_deleting_cascades() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        let copy = clone_recipe(&c, id).unwrap().unwrap();
        assert_eq!(recipe(&c, copy).unwrap().unwrap().steps, ["Mix", "Bake"]);
        // Independent after the copy.
        save_recipe(&c, Some(copy), &RecipeInput { steps: vec!["Eat".into()], ..cake(flour_id) }).unwrap();
        assert_eq!(recipe(&c, id).unwrap().unwrap().steps, ["Mix", "Bake"]);

        let count = |id: i64| -> i64 {
            c.query_row("SELECT COUNT(*) FROM recipe_step WHERE recipe_id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!((count(id), count(copy)), (2, 1));
        delete_recipe(&c, id).unwrap();
        assert_eq!((count(id), count(copy)), (0, 1), "the steps go with the recipe, only its own");
    }

    #[test]
    fn piece_weight_round_trips() {
        let c = mem();
        let id = save_ingredient(&c, None, &Ingredient { name: "Egg".into(), grams_per_piece: Some(50.0), ..flour() }).unwrap();
        assert_eq!(ingredient(&c, id).unwrap().unwrap().grams_per_piece, Some(50.0));
        save_ingredient(&c, Some(id), &Ingredient { name: "Egg".into(), grams_per_piece: None, ..flour() }).unwrap();
        assert_eq!(ingredients(&c, "egg").unwrap()[0].grams_per_piece, None);
    }

    fn shop(c: &Connection, ingredient_id: i64, name: &str, quantity: f64, unit: &str) {
        add_to_shopping(
            c,
            &[ShopLine { ingredient_id, name: name.into(), quantity, unit: unit.into() }],
        )
        .unwrap();
    }

    /// (name, quantity, unit, checked) of every item, in list order.
    fn list(c: &Connection) -> Vec<(String, Option<f64>, Option<String>, bool)> {
        shopping_items(c).unwrap().into_iter().map(|i| (i.name, i.quantity, i.unit, i.checked)).collect()
    }

    #[test]
    fn shopping_merges_masses_and_volumes() {
        let c = mem();
        let (flour_id, milk_id) = (ingredient_named(&c, "Flour"), ingredient_named(&c, "Milk"));
        shop(&c, flour_id, "Flour", 500.0, "g");
        shop(&c, flour_id, "Flour", 1.0, "kg"); // g + kg: one item, stored in g
        shop(&c, milk_id, "Milk", 200.0, "ml");
        shop(&c, milk_id, "Milk", 1.5, "l"); // ml + l: one item, stored in ml
        assert_eq!(
            list(&c),
            [
                ("Flour".to_string(), Some(1500.0), Some("g".to_string()), false),
                ("Milk".to_string(), Some(1700.0), Some("ml".to_string()), false),
            ]
        );
        assert_eq!(counts(&c).unwrap().shopping, 2);
    }

    #[test]
    fn shopping_merges_other_units_only_when_equal() {
        let c = mem();
        let egg = ingredient_named(&c, "Egg");
        shop(&c, egg, "Egg", 2.0, "pc");
        shop(&c, egg, "Egg", 3.0, "pc"); // same unit: merged
        shop(&c, egg, "Egg", 1.0, "cup"); // another unit: separate
        shop(&c, egg, "Egg", 1.0, "g"); // a mass is not a piece: separate
        shop(&c, egg, "Egg", 2.0, "tbsp");
        shop(&c, egg, "Egg", 1.0, "tbsp");
        let got: Vec<_> = list(&c).into_iter().map(|(_, q, u, _)| (q.unwrap(), u.unwrap())).collect();
        assert_eq!(
            got,
            [(5.0, "pc".to_string()), (1.0, "cup".to_string()), (1.0, "g".to_string()), (3.0, "tbsp".to_string())]
        );
        // Different ingredients never merge, even with the same unit.
        let salt = ingredient_named(&c, "Salt");
        shop(&c, salt, "Salt", 1.0, "pc");
        assert_eq!(shopping_items(&c).unwrap().len(), 5);
    }

    #[test]
    fn shopping_checked_items_are_not_merged_into() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        shop(&c, flour_id, "Flour", 500.0, "g");
        let first = shopping_items(&c).unwrap()[0].id;
        assert!(set_shopping_checked(&c, first, true).unwrap());
        shop(&c, flour_id, "Flour", 250.0, "g"); // the first is already bought: a new item
        let items_now = shopping_items(&c).unwrap();
        assert_eq!(items_now.len(), 2);
        assert_eq!((items_now[0].quantity, items_now[0].checked), (Some(250.0), false)); // open items come first
        assert_eq!((items_now[1].quantity, items_now[1].checked), (Some(500.0), true));
        shop(&c, flour_id, "Flour", 250.0, "g"); // and now merges into the open one
        assert_eq!(shopping_items(&c).unwrap()[0].quantity, Some(500.0));
        assert_eq!(shopping_items(&c).unwrap().len(), 2);
        // Unchecking brings it back among the open items.
        assert!(set_shopping_checked(&c, first, false).unwrap());
        assert!(!set_shopping_checked(&c, 999, true).unwrap());
        assert_eq!(counts(&c).unwrap().shopping, 2);
    }

    #[test]
    fn shopping_custom_items_clearing_and_deleted_ingredients() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        add_custom_shopping_item(&c, "Paper towels").unwrap();
        add_custom_shopping_item(&c, "Paper towels").unwrap(); // custom items are never merged
        shop(&c, flour_id, "Flour", 1.0, "kg");
        assert_eq!(shopping_items(&c).unwrap().len(), 3);
        assert_eq!(list(&c)[0], ("Paper towels".to_string(), None, None, false));

        // The item outlives its ingredient and keeps its name (ON DELETE SET NULL).
        assert!(delete_ingredient(&c, flour_id).unwrap().is_empty());
        let flour_item = shopping_items(&c).unwrap().into_iter().find(|i| i.name == "Flour").unwrap();
        assert_eq!((flour_item.ingredient_id, flour_item.quantity), (None, Some(1000.0)));

        let ids: Vec<i64> = shopping_items(&c).unwrap().iter().map(|i| i.id).collect();
        set_shopping_checked(&c, ids[0], true).unwrap();
        clear_shopping(&c, true).unwrap();
        assert_eq!(shopping_items(&c).unwrap().len(), 2);
        delete_shopping_item(&c, ids[1]).unwrap();
        delete_shopping_item(&c, ids[1]).unwrap(); // already gone is fine
        assert_eq!(shopping_items(&c).unwrap().len(), 1);
        clear_shopping(&c, false).unwrap();
        assert!(shopping_items(&c).unwrap().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn database_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("foodpal-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.db");
        std::fs::write(&path, b"").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        drop(open(&path).unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn backup_snapshot_opens_as_sqlite_and_cleans_up() {
        let c = mem();
        let flour_id = ingredient_named(&c, "Flour");
        let id = save_recipe(&c, None, &cake(flour_id)).unwrap();
        set_photo(&c, id, "image/png", b"png").unwrap();
        add_custom_shopping_item(&c, "Salt").unwrap();
        c.execute("INSERT INTO account (username, password_hash, admin) VALUES ('ann', 'h', 1)", []).unwrap();
        c.execute("INSERT INTO session (token_hash, account_id, expires) VALUES ('t', 1, unixepoch() + 60)", []).unwrap();

        let snap = snapshot(&c).unwrap();
        let (dir, path) = (snap.dir.clone(), snap.path.clone());
        assert!(path.is_file());
        {
            let copy = Connection::open(&path).unwrap();
            let titles: Vec<String> = recipes(&copy, "", Scope::All).unwrap().into_iter().map(|r| r.title).collect();
            assert_eq!(titles, ["Cake"]);
            assert_eq!(items(&copy, id).unwrap().len(), 1);
            assert_eq!(photo(&copy, id).unwrap().unwrap().1, b"png");
            assert_eq!(recipe(&copy, id).unwrap().unwrap().steps, ["Mix", "Bake"], "the steps are in the backup");
            assert_eq!(shopping_items(&copy).unwrap().len(), 1);
            let count = |t: &str| copy.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
            assert_eq!((count("account"), count("session")), (1, 0), "accounts yes, sessions no");
            let check: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            assert_eq!(check, "ok");
        }
        drop(snap);
        assert!(!dir.exists(), "the temp directory is removed");
        // Two snapshots never share a path.
        let (a, b) = (snapshot(&c).unwrap(), snapshot(&c).unwrap());
        assert_ne!(a.path, b.path);
        let date = today(&c).unwrap();
        assert!(date.len() == 10 && date.starts_with("20"), "{date}");
    }
}

