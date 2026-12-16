mod db;
mod nutrition;
mod prefs;
mod views;

use axum::{
    Form, Json, Router,
    extract::{FromRequestParts, Path, Query, Request, State},
    http::{Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use db::{Ingredient, RecipeInput, Scope};
use maud::Html;
use rusqlite::Connection;
use serde::Deserialize;
use std::sync::{Arc, Mutex, MutexGuard};
use views::{Card, IngredientForm, ListQuery, RecipeForm, RowForm, Shell};

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    http: reqwest::Client,
    /// `FOODPAL_USDA_KEY` as found at startup (may be empty); a key saved in Settings wins over it, see `usda_key`.
    usda_env: Arc<str>,
}

impl AppState {
    fn db(&self) -> MutexGuard<'_, Connection> {
        // A poisoned lock only means another handler panicked; the connection is still fine.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What every page needs around its content: appearance, folders and counts for the sidebar.
    fn shell(&self, back: &str) -> rusqlite::Result<Shell> {
        let c = self.db();
        Ok(Shell {
            prefs: prefs::load(&c)?,
            folders: db::folders(&c)?,
            counts: db::counts(&c)?,
            back: back.into(),
        })
    }
}

/// Handlers take a `Shell` to render a full page. `back` is where the theme toggle returns to: the
/// current page for a GET, the home page otherwise (a POST has no page of its own to come back to).
impl FromRequestParts<AppState> for Shell {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, s: &AppState) -> Result<Self, AppError> {
        let back = match (&parts.method, parts.uri.path()) {
            (&Method::GET, _) => parts.uri.path_and_query().map_or("/", |p| p.as_str()),
            (_, "/settings") => "/settings",
            _ => "/",
        };
        Ok(s.shell(back)?)
    }
}

enum AppError {
    NotFound,
    BadRequest(String),
    Internal(String),
}

impl<E: std::error::Error> From<E> for AppError {
    fn from(e: E) -> Self {
        AppError::Internal(e.to_string())
    }
}

/// Travels on the response from `AppError::into_response` to `error_pages`, which renders the page.
#[derive(Clone)]
struct ErrorPage {
    title: &'static str,
    message: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, title, message) = match self {
            AppError::NotFound => (
                StatusCode::NOT_FOUND,
                "Page not found",
                "We could not find that page.".to_string(),
            ),
            AppError::BadRequest(m) => (StatusCode::BAD_REQUEST, "Request not accepted", m),
            AppError::Internal(e) => {
                eprintln!("internal error: {e}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong",
                    "The server hit an unexpected error. Please try again.".to_string(),
                )
            }
        };
        let mut res = status.into_response();
        res.extensions_mut().insert(ErrorPage { title, message });
        res
    }
}

/// Renders error responses as full pages (with the sidebar and the user's appearance), which a bare
/// `IntoResponse` cannot do because it has no access to the database.
async fn error_pages(State(s): State<AppState>, req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let res = next.run(req).await;
    let status = res.status();
    let page = match res.extensions().get::<ErrorPage>().cloned() {
        Some(page) => page,
        // Axum's own rejections (an id that is not a number, a form with missing fields) are bare
        // text; give them the same page. The JSON API keeps its plain answers.
        None if !api && status.is_client_error() && is_plain_text(&res) => {
            let (title, message) = match status {
                StatusCode::NOT_FOUND => ("Page not found", "We could not find that page."),
                StatusCode::METHOD_NOT_ALLOWED => (
                    "Action not allowed",
                    "That page does not accept this kind of request.",
                ),
                _ => (
                    "Request not accepted",
                    "FoodPal could not read that request. Go back and check the form.",
                ),
            };
            ErrorPage {
                title,
                message: message.to_string(),
            }
        }
        None => return res,
    };
    let sh = s.shell("/").unwrap_or_else(|_| Shell::plain());
    (status, views::error_page(&sh, page.title, &page.message)).into_response()
}

fn is_plain_text(res: &Response) -> bool {
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    content_type.is_none_or(|v| v.starts_with("text/plain"))
}

type Res<T = Response> = Result<T, AppError>;

fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/assets/style.css", get(css))
        .route("/assets/app.js", get(js))
        .route("/recipes", post(create_recipe))
        .route("/recipes/new", get(new_recipe))
        .route("/recipes/{id}", get(show_recipe).post(update_recipe))
        .route("/recipes/{id}/edit", get(edit_recipe))
        .route("/recipes/{id}/delete", post(delete_recipe))
        .route("/recipes/{id}/favorite", post(toggle_favorite))
        .route("/recipes/{id}/clone", post(clone_recipe))
        .route("/recipes/{id}/move", post(move_recipe))
        .route("/folders", post(create_folder))
        .route("/folders/new", get(new_folder))
        .route("/folders/{id}", post(rename_folder))
        .route("/folders/{id}/delete", post(delete_folder))
        .route("/ingredients", get(ingredients).post(create_ingredient))
        .route("/ingredients/new", get(new_ingredient))
        .route("/ingredients/{id}", post(update_ingredient))
        .route("/ingredients/{id}/edit", get(edit_ingredient))
        .route("/ingredients/{id}/delete", post(delete_ingredient))
        .route("/settings", get(settings).post(save_settings))
        .route("/settings/remove", post(remove_key))
        .route("/settings/appearance", post(save_appearance))
        .route("/api/ingredients", get(api_ingredients))
        .route("/api/lookup", get(lookup))
        .route("/api/barcode/{code}", get(barcode))
        .fallback(|| async { AppError::NotFound })
        .layer(middleware::from_fn_with_state(state.clone(), error_pages))
        .with_state(state)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    load_dotenv();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

/// An environment variable, or `default` if it is unset or empty (`FOODPAL_DB=` in a `.env` file means "not set").
fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.into())
}

/// One `.env` line as (key, value): None for blank lines, `#` comments and lines without `=`.
/// One pair of surrounding quotes is stripped from the value.
fn parse_env_line(line: &str) -> Option<(&str, &str)> {
    let (k, v) = line.trim().split_once('=')?;
    let (k, v) = (k.trim(), v.trim());
    let v = ['"', '\'']
        .into_iter()
        .find_map(|q| v.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(v);
    // NUL would make `set_var` panic.
    (!k.is_empty() && !k.starts_with('#') && !k.contains('\0') && !v.contains('\0'))
        .then_some((k, v))
}

/// Loads `.env` from the working directory, if there is one. Variables that are already set win over the file.
fn load_dotenv() {
    let Ok(text) = std::fs::read_to_string(".env") else {
        return;
    };
    for (k, v) in text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(parse_env_line)
    {
        if std::env::var_os(k).is_none() {
            // SAFETY: this runs first in `main`, before the tokio runtime exists, so no other thread can read the environment.
            unsafe { std::env::set_var(k, v) };
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = env_or("FOODPAL_DB", "foodpal.db");
    let addr = env_or("FOODPAL_ADDR", "0.0.0.0:8080");
    let usda_env = std::env::var("FOODPAL_USDA_KEY").unwrap_or_default();
    let state = AppState {
        db: Arc::new(Mutex::new(db::open(&path)?)),
        http: nutrition::client()?,
        usda_env: usda_env.into(),
    };
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("FoodPal listening on http://{addr} (database: {path})");
    axum::serve(listener, app(state)).await?;
    Ok(())
}

async fn css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        views::CSS,
    )
}

async fn js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        views::JS,
    )
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
struct NameForm {
    #[serde(default)]
    name: String,
}

fn redirect(to: &str) -> Res {
    Ok(Redirect::to(to).into_response())
}

/// The first value of a query parameter.
fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// A folder id from a form: empty means unfiled.
fn parse_folder_id(raw: &str) -> Result<Option<i64>, String> {
    match raw.trim() {
        "" => Ok(None),
        v => v
            .parse()
            .map(Some)
            .map_err(|_| "Choose a folder from the list.".to_string()),
    }
}

// ---------- recipes ----------

/// Recipes in `scope` matching the search, with kcal per serving and allergens; those containing any `free_of` allergen are left out.
fn recipe_cards(
    c: &Connection,
    q: &str,
    scope: Scope,
    free_of: &[&str],
) -> rusqlite::Result<Vec<Card>> {
    let mut cards = Vec::new();
    for recipe in db::recipes(c, q, scope)? {
        let items = db::items(c, recipe.id)?;
        let allergens = db::recipe_allergens(&items);
        if allergens.iter().any(|a| free_of.contains(a)) {
            continue;
        }
        let kcal = nutrition::totals(&items).kcal / recipe.servings as f64;
        cards.push(Card {
            recipe,
            kcal,
            allergens,
        });
    }
    Ok(cards)
}

/// `folder=<id>|unfiled` wins over `fav=1`; anything unreadable shows all recipes.
fn parse_scope(params: &[(String, String)]) -> Scope {
    match param(params, "folder") {
        Some("unfiled") => Scope::Unfiled,
        Some(v) => v.parse().map_or(Scope::All, Scope::Folder),
        None if param(params, "fav") == Some("1") => Scope::Favorites,
        None => Scope::All,
    }
}

async fn index(
    State(s): State<AppState>,
    sh: Shell,
    Query(params): Query<Vec<(String, String)>>,
) -> Res<Html> {
    // `free_of` repeats once per ticked allergen, which a struct cannot take, so read the raw pairs.
    let q = ListQuery {
        scope: parse_scope(&params),
        q: param(&params, "q").unwrap_or_default().trim().to_string(),
        free_of: db::known_allergens(
            params
                .iter()
                .filter(|(k, _)| k == "free_of")
                .map(|(_, v)| v.as_str()),
        ),
        view: param(&params, "view").and_then(|v| prefs::pick(&prefs::VIEWS, v)),
    };
    if let Scope::Folder(id) = q.scope
        && !sh.folders.iter().any(|f| f.id == id)
    {
        return Err(AppError::NotFound);
    }
    let cards = recipe_cards(&s.db(), &q.q, q.scope, &q.free_of)?;
    Ok(views::index(&sh, &q, &cards))
}

#[derive(Deserialize)]
struct Scale {
    servings: Option<String>,
}

async fn show_recipe(
    State(s): State<AppState>,
    sh: Shell,
    Path(id): Path<i64>,
    Query(sc): Query<Scale>,
) -> Res<Html> {
    let c = s.db();
    let r = db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    let items = db::items(&c, id)?;
    // Missing or invalid ?servings= falls back to the recipe's own servings.
    let n = sc
        .servings
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(r.servings);
    Ok(views::recipe(
        &sh,
        &r,
        &items,
        n,
        &db::recipe_allergens(&items),
    ))
}

async fn new_recipe(
    State(s): State<AppState>,
    sh: Shell,
    Query(params): Query<Vec<(String, String)>>,
) -> Res<Html> {
    // ?folder=<id> preselects a folder (when creating from inside one); unknown ids are ignored.
    let folder = param(&params, "folder")
        .and_then(|v| v.parse().ok())
        .filter(|id| sh.folders.iter().any(|f| f.id == *id));
    let ings = db::ingredients(&s.db(), "")?;
    Ok(views::recipe_form(
        &sh,
        "/recipes",
        "New recipe",
        &RecipeForm::blank(folder),
        &ings,
        None,
    ))
}

async fn edit_recipe(State(s): State<AppState>, sh: Shell, Path(id): Path<i64>) -> Res<Html> {
    let c = s.db();
    let r = db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    let form = RecipeForm::from_db(&r, &db::items(&c, id)?);
    let ings = db::ingredients(&c, "")?;
    Ok(views::recipe_form(
        &sh,
        &format!("/recipes/{id}"),
        "Edit recipe",
        &form,
        &ings,
        None,
    ))
}

async fn create_recipe(
    State(s): State<AppState>,
    sh: Shell,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    save_recipe(&s, &sh, None, fields)
}

async fn update_recipe(
    State(s): State<AppState>,
    sh: Shell,
    Path(id): Path<i64>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    save_recipe(&s, &sh, Some(id), fields)
}

fn save_recipe(s: &AppState, sh: &Shell, id: Option<i64>, fields: Vec<(String, String)>) -> Res {
    let c = s.db();
    if let Some(id) = id {
        db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    }
    let form = parse_recipe_form(fields);
    let error = match validate_recipe(&form) {
        Ok(input)
            if input
                .folder_id
                .is_some_and(|f| !sh.folders.iter().any(|x| x.id == f)) =>
        {
            "Choose a folder from the list.".to_string()
        }
        Ok(input) => match db::save_recipe(&c, id, &input) {
            Ok(id) => return redirect(&format!("/recipes/{id}")),
            Err(e) if db::is_constraint(&e) => "Choose ingredients from the list.".to_string(),
            Err(e) => return Err(e.into()),
        },
        Err(e) => e,
    };
    let (action, heading) = match id {
        Some(id) => (format!("/recipes/{id}"), "Edit recipe"),
        None => ("/recipes".to_string(), "New recipe"),
    };
    let page = views::recipe_form(
        sh,
        &action,
        heading,
        &form,
        &db::ingredients(&c, "")?,
        Some(&error),
    );
    Ok((StatusCode::BAD_REQUEST, page).into_response())
}

/// Deleting returns to the folder the recipe was in.
async fn delete_recipe(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    let c = s.db();
    let folder = db::recipe(&c, id)?.and_then(|r| r.folder_id);
    db::delete_recipe(&c, id)?;
    redirect(&match folder {
        Some(f) => format!("/?folder={f}"),
        None => "/".to_string(),
    })
}

async fn toggle_favorite(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    if !db::toggle_favorite(&s.db(), id)? {
        return Err(AppError::NotFound);
    }
    redirect(&format!("/recipes/{id}"))
}

async fn clone_recipe(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    let new_id = db::clone_recipe(&s.db(), id)?.ok_or(AppError::NotFound)?;
    redirect(&format!("/recipes/{new_id}"))
}

async fn move_recipe(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    let c = s.db();
    let raw = fields
        .iter()
        .rev()
        .find(|(k, _)| k == "folder_id")
        .map_or("", |(_, v)| v.as_str());
    let folder_id = parse_folder_id(raw).map_err(AppError::BadRequest)?;
    if let Some(f) = folder_id
        && db::folder(&c, f)?.is_none()
    {
        return Err(AppError::BadRequest(
            "Choose a folder from the list.".into(),
        ));
    }
    if !db::move_recipe(&c, id, folder_id)? {
        return Err(AppError::NotFound);
    }
    redirect(&format!("/recipes/{id}"))
}

/// Repeated `ingredient_id` / `quantity` / `unit` fields arrive in row order, so zip them back into rows.
fn parse_recipe_form(fields: Vec<(String, String)>) -> RecipeForm {
    let mut f = RecipeForm::default();
    let (mut ids, mut quantities, mut units) = (Vec::new(), Vec::new(), Vec::new());
    for (k, v) in fields {
        match k.as_str() {
            "title" => f.title = v,
            "servings" => f.servings = v,
            "steps" => f.steps = v,
            "folder_id" => f.folder_id = v,
            "ingredient_id" => ids.push(v),
            "quantity" => quantities.push(v),
            "unit" => units.push(v),
            _ => {}
        }
    }
    f.rows = ids
        .into_iter()
        .zip(quantities)
        .zip(units)
        .map(|((ingredient_id, quantity), unit)| RowForm {
            ingredient_id,
            quantity,
            unit,
        })
        .collect();
    f
}

/// Parses a finite number in 0..=1e9 (the cap keeps scaled totals finite).
fn number(s: &str, label: &str) -> Result<f64, String> {
    match s.trim().parse::<f64>() {
        Ok(v) if (0.0..=1e9).contains(&v) => Ok(v.abs()), // abs turns -0 into 0
        _ => Err(format!(
            "{label} must be a number between 0 and 1,000,000,000."
        )),
    }
}

fn validate_recipe(f: &RecipeForm) -> Result<RecipeInput, String> {
    let title = f.title.trim().to_string();
    if title.is_empty() {
        return Err("Title is required.".into());
    }
    let servings = f
        .servings
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 1)
        .ok_or("Servings must be a whole number, at least 1.")?;
    let folder_id = parse_folder_id(&f.folder_id)?;
    let mut items = Vec::new();
    for r in &f.rows {
        if r.ingredient_id.is_empty() && r.quantity.trim().is_empty() {
            continue; // untouched row
        }
        let id = r
            .ingredient_id
            .parse::<i64>()
            .map_err(|_| "Choose an ingredient for every row.")?;
        let quantity = number(&r.quantity, "Quantity")?;
        if !nutrition::UNITS.contains(&r.unit.as_str()) {
            return Err("Choose a valid unit.".into());
        }
        items.push((id, quantity, r.unit.clone()));
    }
    let steps: Vec<&str> = f
        .steps
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    Ok(RecipeInput {
        title,
        servings,
        steps: steps.join("\n"),
        folder_id,
        items,
    })
}

// ---------- folders ----------

const FOLDER_NAME_MAX: usize = 60;

fn validate_folder_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Enter a folder name.".into());
    }
    if name.chars().count() > FOLDER_NAME_MAX {
        return Err(format!(
            "Folder names have at most {FOLDER_NAME_MAX} characters."
        ));
    }
    if name.chars().any(char::is_control) {
        return Err("Folder names cannot contain control characters.".into());
    }
    Ok(name.to_string())
}

fn duplicate_folder(name: &str) -> String {
    format!("A folder named \u{201c}{name}\u{201d} already exists. Names are not case sensitive.")
}

async fn new_folder(sh: Shell) -> Html {
    views::folder_form(&sh, "/folders", "New folder", "", "/", None)
}

async fn create_folder(State(s): State<AppState>, sh: Shell, Form(f): Form<NameForm>) -> Res {
    let error = match validate_folder_name(&f.name) {
        Ok(name) => match db::create_folder(&s.db(), &name) {
            Ok(id) => return redirect(&format!("/?folder={id}")),
            Err(e) if db::is_constraint(&e) => duplicate_folder(&name),
            Err(e) => return Err(e.into()),
        },
        Err(e) => e,
    };
    Ok((
        StatusCode::BAD_REQUEST,
        views::folder_form(&sh, "/folders", "New folder", &f.name, "/", Some(&error)),
    )
        .into_response())
}

async fn rename_folder(
    State(s): State<AppState>,
    sh: Shell,
    Path(id): Path<i64>,
    Form(f): Form<NameForm>,
) -> Res {
    let c = s.db();
    db::folder(&c, id)?.ok_or(AppError::NotFound)?;
    let error = match validate_folder_name(&f.name) {
        Ok(name) => match db::rename_folder(&c, id, &name) {
            Ok(_) => return redirect(&format!("/?folder={id}")),
            Err(e) if db::is_constraint(&e) => duplicate_folder(&name),
            Err(e) => return Err(e.into()),
        },
        Err(e) => e,
    };
    let (action, cancel) = (format!("/folders/{id}"), format!("/?folder={id}"));
    Ok((
        StatusCode::BAD_REQUEST,
        views::folder_form(
            &sh,
            &action,
            "Rename folder",
            &f.name,
            &cancel,
            Some(&error),
        ),
    )
        .into_response())
}

/// The folder's recipes become unfiled (ON DELETE SET NULL).
async fn delete_folder(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    db::delete_folder(&s.db(), id)?;
    redirect("/")
}

// ---------- ingredients ----------

async fn ingredients(State(s): State<AppState>, sh: Shell, Query(f): Query<Search>) -> Res<Html> {
    Ok(views::ingredients(
        &sh,
        &db::ingredients(&s.db(), f.q.trim())?,
        f.q.trim(),
        None,
    ))
}

/// The ingredient list as JSON, for the recipe form's combobox to refresh itself.
async fn api_ingredients(State(s): State<AppState>) -> Res<Json<serde_json::Value>> {
    Ok(Json(views::ingredient_data(&db::ingredients(&s.db(), "")?)))
}

/// `?name=` prefills the name (the recipe form's "Create ..." option uses it).
async fn new_ingredient(sh: Shell, Query(params): Query<Vec<(String, String)>>) -> Html {
    let name = param(&params, "name")
        .unwrap_or_default()
        .trim()
        .chars()
        .take(200)
        .collect();
    views::ingredient_form(
        &sh,
        "/ingredients",
        "New ingredient",
        &IngredientForm {
            name,
            ..IngredientForm::blank()
        },
        None,
    )
}

async fn edit_ingredient(State(s): State<AppState>, sh: Shell, Path(id): Path<i64>) -> Res<Html> {
    let i = db::ingredient(&s.db(), id)?.ok_or(AppError::NotFound)?;
    Ok(views::ingredient_form(
        &sh,
        &format!("/ingredients/{id}"),
        "Edit ingredient",
        &(&i).into(),
        None,
    ))
}

async fn create_ingredient(
    State(s): State<AppState>,
    sh: Shell,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    save_ingredient(&s, &sh, None, parse_ingredient_form(fields))
}

async fn update_ingredient(
    State(s): State<AppState>,
    sh: Shell,
    Path(id): Path<i64>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    save_ingredient(&s, &sh, Some(id), parse_ingredient_form(fields))
}

/// `allergens` repeats once per ticked checkbox; unknown keys are dropped.
fn parse_ingredient_form(fields: Vec<(String, String)>) -> IngredientForm {
    let mut f = IngredientForm::default();
    for (k, v) in &fields {
        match k.as_str() {
            "name" => f.name = v.clone(),
            "kcal" => f.kcal = v.clone(),
            "protein" => f.protein = v.clone(),
            "fat" => f.fat = v.clone(),
            "carbs" => f.carbs = v.clone(),
            _ => {}
        }
    }
    f.allergens = db::known_allergens(
        fields
            .iter()
            .filter(|(k, _)| k == "allergens")
            .map(|(_, v)| v.as_str()),
    );
    f
}

fn save_ingredient(s: &AppState, sh: &Shell, id: Option<i64>, form: IngredientForm) -> Res {
    let c = s.db();
    if let Some(id) = id {
        db::ingredient(&c, id)?.ok_or(AppError::NotFound)?;
    }
    let error = match validate_ingredient(&form) {
        Ok(i) => match db::save_ingredient(&c, id, &i) {
            Ok(_) => return redirect("/ingredients"),
            Err(e) if db::is_constraint(&e) => {
                "An ingredient with that name already exists.".to_string()
            }
            Err(e) => return Err(e.into()),
        },
        Err(e) => e,
    };
    let (action, heading) = match id {
        Some(id) => (format!("/ingredients/{id}"), "Edit ingredient"),
        None => ("/ingredients".to_string(), "New ingredient"),
    };
    Ok((
        StatusCode::BAD_REQUEST,
        views::ingredient_form(sh, &action, heading, &form, Some(&error)),
    )
        .into_response())
}

fn validate_ingredient(f: &IngredientForm) -> Result<Ingredient, String> {
    let name = f.name.trim().to_string();
    if name.is_empty() {
        return Err("Name is required.".into());
    }
    Ok(Ingredient {
        id: 0,
        name,
        kcal: number(&f.kcal, "Calories")?,
        protein: number(&f.protein, "Protein")?,
        fat: number(&f.fat, "Fat")?,
        carbs: number(&f.carbs, "Carbs")?,
        allergens: f.allergens.clone(),
    })
}

async fn delete_ingredient(State(s): State<AppState>, sh: Shell, Path(id): Path<i64>) -> Res {
    let c = s.db();
    let ing = db::ingredient(&c, id)?.ok_or(AppError::NotFound)?;
    let used_by = db::delete_ingredient(&c, id)?;
    if used_by.is_empty() {
        return redirect("/ingredients");
    }
    let msg = format!(
        "Cannot delete \"{}\" because it is used by: {}.",
        ing.name,
        used_by.join(", ")
    );
    let page = views::ingredients(&sh, &db::ingredients(&c, "")?, "", Some(&msg));
    Ok((StatusCode::CONFLICT, page).into_response())
}

// ---------- settings ----------

const USDA_KEY_SETTING: &str = "usda_api_key";

#[derive(Clone, Copy, Debug, PartialEq)]
enum KeySource {
    Saved,
    Env,
    Demo,
}

impl KeySource {
    fn label(self) -> &'static str {
        match self {
            KeySource::Saved => "Saved in settings",
            KeySource::Env => "From environment (FOODPAL_USDA_KEY)",
            KeySource::Demo => "Using DEMO_KEY",
        }
    }
}

/// The USDA API key to use and where it comes from: the key saved in Settings, else the environment's, else the shared DEMO_KEY.
/// Empty values count as missing.
fn usda_key(c: &Connection, env_key: &str) -> rusqlite::Result<(KeySource, String)> {
    let saved = db::setting(c, USDA_KEY_SETTING)?.unwrap_or_default();
    let (saved, env) = (saved.trim(), env_key.trim());
    Ok(if !saved.is_empty() {
        (KeySource::Saved, saved.into())
    } else if !env.is_empty() {
        (KeySource::Env, env.into())
    } else {
        (KeySource::Demo, "DEMO_KEY".into())
    })
}

/// Four bullets plus the last 4 characters of the key; keys of 4 or fewer characters are not shown at all.
fn mask_key(key: &str) -> String {
    let n = key.chars().count();
    let tail: String = if n > 4 {
        key.chars().skip(n - 4).collect()
    } else {
        String::new()
    };
    format!("\u{2022}\u{2022}\u{2022}\u{2022}{tail}")
}

/// Trims and checks an API key. USDA keys are 40 letters and digits; the length is not enforced, only a sane cap.
fn validate_api_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
    if key.is_empty() {
        return Err("Enter an API key.".into());
    }
    if key.len() > 100 || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("An API key has at most 100 characters and only letters and digits.".into());
    }
    Ok(key.to_string())
}

fn settings_page(s: &AppState, sh: &Shell, notice: Option<&str>, error: Option<&str>) -> Res<Html> {
    let (source, key) = usda_key(&s.db(), &s.usda_env)?;
    // The full key is never sent to the browser. DEMO_KEY is public, so it needs no mask.
    let masked = (source != KeySource::Demo).then(|| mask_key(&key));
    Ok(views::settings(
        sh,
        source.label(),
        masked.as_deref(),
        source == KeySource::Saved,
        notice,
        error,
    ))
}

async fn settings(State(s): State<AppState>, sh: Shell) -> Res<Html> {
    settings_page(&s, &sh, None, None)
}

#[derive(Deserialize)]
struct KeyForm {
    #[serde(default)]
    usda_api_key: String,
}

async fn save_settings(State(s): State<AppState>, sh: Shell, Form(f): Form<KeyForm>) -> Res {
    let key = match validate_api_key(&f.usda_api_key) {
        Ok(k) => k,
        Err(e) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                settings_page(&s, &sh, None, Some(&e))?,
            )
                .into_response());
        }
    };
    db::set_setting(&s.db(), USDA_KEY_SETTING, &key)?;
    // The key stays saved whatever the test says; the test only tells the user whether it works.
    // shortcut: re-renders after the POST instead of redirecting, so a browser refresh asks to resubmit the form.
    let page = match nutrition::test_key(&s.http, &key).await {
        Ok(()) => settings_page(&s, &sh, Some("Key saved and working."), None)?,
        Err(e) => {
            let msg = match e.status() {
                Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                    "Key saved, but USDA rejected it (check for typos)."
                }
                _ => "Key saved. Could not reach USDA to test it.",
            };
            // without_url: the request URL contains the API key.
            eprintln!("key test failed: {}", e.without_url());
            settings_page(&s, &sh, None, Some(msg))?
        }
    };
    Ok(page.into_response())
}

async fn remove_key(State(s): State<AppState>) -> Res {
    db::delete_setting(&s.db(), USDA_KEY_SETTING)?;
    redirect("/settings")
}

/// Partial update of the appearance preferences. Any value outside its allowlist rejects the request (nothing is stored);
/// `back` is only followed if it is a local path. Used by the settings form and the sidebar's theme toggle.
async fn save_appearance(
    State(s): State<AppState>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    let update = prefs::parse_update(&fields).map_err(AppError::BadRequest)?;
    prefs::save(&s.db(), &update)?;
    let back = fields
        .iter()
        .rev()
        .find(|(k, _)| k == "back")
        .and_then(|(_, v)| prefs::local_path(v));
    redirect(back.unwrap_or("/settings"))
}

// ---------- lookups ----------

/// USDA FoodData Central name search. 429 tells the page that the key's rate limit is used up, 403 that USDA rejected the key.
async fn lookup(State(s): State<AppState>, Query(f): Query<Search>) -> Response {
    let q = f.q.trim();
    if q.is_empty() {
        return Json(serde_json::json!([])).into_response();
    }
    // Resolved per lookup so a key saved in Settings applies at once. The guard must not live across the await below.
    let key = usda_key(&s.db(), &s.usda_env);
    let (_, key) = match key {
        Ok(k) => k,
        Err(e) => return AppError::from(e).into_response(),
    };
    match nutrition::lookup(&s.http, &key, q).await {
        Ok(hits) => Json(hits).into_response(),
        Err(e) => {
            let status = match e.status() {
                Some(StatusCode::TOO_MANY_REQUESTS) => StatusCode::TOO_MANY_REQUESTS,
                Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => StatusCode::FORBIDDEN,
                _ => StatusCode::BAD_GATEWAY,
            };
            // without_url: the request URL contains the API key.
            eprintln!("lookup failed: {}", e.without_url());
            (status, Json(serde_json::json!([]))).into_response()
        }
    }
}

fn valid_barcode(code: &str) -> bool {
    (8..=14).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit())
}

/// Open Food Facts barcode lookup: 400 for a malformed code, 404 if OFF does not know it.
async fn barcode(State(s): State<AppState>, Path(code): Path<String>) -> Response {
    let fail = |status, msg| (status, Json(serde_json::json!({ "error": msg }))).into_response();
    if !valid_barcode(&code) {
        return fail(StatusCode::BAD_REQUEST, "Barcode must be 8 to 14 digits");
    }
    match nutrition::barcode(&s.http, &code).await {
        Ok(Some(hit)) => Json(hit).into_response(),
        Ok(None) => fail(StatusCode::NOT_FOUND, "No product found"),
        Err(e) => {
            eprintln!("barcode lookup failed: {}", e.without_url());
            fail(StatusCode::BAD_GATEWAY, "Lookup failed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn recipe_form_parsing() {
        let f = parse_recipe_form(pairs(&[
            ("title", "  Soup "),
            ("servings", "2"),
            ("ingredient_id", "3"),
            ("quantity", "1.5"),
            ("unit", "kg"),
            ("ingredient_id", ""), // untouched row is skipped
            ("quantity", ""),
            ("unit", "g"),
            ("ingredient_id", "4"),
            ("quantity", "2"),
            ("unit", "pc"),
            ("steps", "Chop\r\n\r\n Boil \r\n"),
        ]));
        let r = validate_recipe(&f).unwrap();
        assert_eq!(
            (r.title.as_str(), r.servings, r.steps.as_str()),
            ("Soup", 2, "Chop\nBoil")
        );
        assert_eq!(
            r.items,
            [(3, 1.5, "kg".to_string()), (4, 2.0, "pc".to_string())]
        );
    }

    #[test]
    fn recipe_validation_errors() {
        let ok = [
            ("title", "T"),
            ("servings", "2"),
            ("ingredient_id", "1"),
            ("quantity", "1"),
            ("unit", "g"),
        ];
        assert!(validate_recipe(&parse_recipe_form(pairs(&ok))).is_ok());
        for (key, bad) in [
            ("title", " "),
            ("servings", "0"),
            ("servings", "x"),
            ("quantity", "-1"),
            ("quantity", "NaN"),
            ("quantity", "inf"),
            ("quantity", ""),
            ("unit", "bushel"),
            ("ingredient_id", ""),
        ] {
            let fields: Vec<_> = ok
                .iter()
                .map(|&(k, v)| if k == key { (k, bad) } else { (k, v) })
                .collect();
            assert!(
                validate_recipe(&parse_recipe_form(pairs(&fields))).is_err(),
                "{key}={bad}"
            );
        }
    }

    #[test]
    fn ingredient_form_allergens() {
        let f = parse_ingredient_form(pairs(&[
            ("name", " Milk "),
            ("kcal", "64"),
            ("protein", "3"),
            ("fat", "3.5"),
            ("carbs", "5"),
            ("allergens", "milk"),
            ("allergens", "bogus"),
            ("allergens", "eggs"),
            ("allergens", "milk"),
            ("unknown", "x"),
        ]));
        let i = validate_ingredient(&f).unwrap();
        assert_eq!(
            (i.name.as_str(), i.kcal, i.allergens),
            ("Milk", 64.0, vec!["eggs", "milk"])
        );
        assert!(
            validate_ingredient(&parse_ingredient_form(pairs(&[
                ("name", "x"),
                ("kcal", "1"),
                ("protein", "1"),
                ("fat", "1"),
                ("carbs", "1")
            ])))
            .unwrap()
            .allergens
            .is_empty()
        );
    }

    #[test]
    fn barcode_validation() {
        for ok in ["12345678", "3017624010701", "12345678901234"] {
            assert!(valid_barcode(ok), "{ok}");
        }
        for bad in [
            "",
            "1234567",
            "123456789012345",
            "3017624a10701",
            "3017 6240107",
            "-3017624010701",
            "\u{663}\u{664}\u{665}\u{666}",
        ] {
            assert!(!valid_barcode(bad), "{bad}");
        }
    }

    #[test]
    fn allergen_union_and_filtering() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let ing = |name: &str, allergens: Vec<&'static str>| {
            let i = Ingredient {
                id: 0,
                name: name.into(),
                kcal: 100.0,
                protein: 0.0,
                fat: 0.0,
                carbs: 0.0,
                allergens,
            };
            db::save_ingredient(&c, None, &i).unwrap()
        };
        let (flour, milk, egg, apple) = (
            ing("Flour", vec!["gluten"]),
            ing("Milk", vec!["milk"]),
            ing("Egg", vec!["eggs", "milk"]),
            ing("Apple", vec![]),
        );
        let recipe = |title: &str, ids: &[i64]| {
            let items = ids.iter().map(|id| (*id, 100.0, "g".to_string())).collect();
            db::save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    servings: 2,
                    steps: String::new(),
                    folder_id: None,
                    items,
                },
            )
            .unwrap();
        };
        recipe("Pancakes", &[flour, milk, egg]);
        recipe("Custard", &[milk, egg]);
        recipe("Salad", &[apple]);
        recipe("Empty", &[]);

        let titles = |q: &str, free_of: &[&str]| -> Vec<String> {
            recipe_cards(&c, q, Scope::All, free_of)
                .unwrap()
                .into_iter()
                .map(|card| card.recipe.title)
                .collect()
        };
        assert_eq!(titles("", &[]), ["Custard", "Empty", "Pancakes", "Salad"]);
        assert_eq!(titles("", &["milk"]), ["Empty", "Salad"]);
        assert_eq!(titles("", &["gluten"]), ["Custard", "Empty", "Salad"]);
        assert_eq!(titles("", &["gluten", "eggs"]), ["Empty", "Salad"]);
        assert_eq!(
            titles("", &["fish"]),
            ["Custard", "Empty", "Pancakes", "Salad"]
        );
        assert_eq!(titles("cake", &["fish"]), ["Pancakes"]);
        assert!(titles("cake", &["milk"]).is_empty());

        let cards = recipe_cards(&c, "", Scope::All, &[]).unwrap();
        assert_eq!(cards[0].allergens, ["eggs", "milk"]); // Custard: union without duplicates
        assert_eq!(cards[2].allergens, ["gluten", "eggs", "milk"]); // Pancakes, in allergen list order
        assert!(cards[3].allergens.is_empty());
        assert_eq!(cards[2].kcal, 150.0); // 3 x 100 g at 100 kcal/100 g for 2 servings
    }

    #[test]
    fn ingredient_validation() {
        let mut f = IngredientForm {
            name: " Rice ".into(),
            ..IngredientForm::blank()
        };
        assert_eq!(validate_ingredient(&f).unwrap().name, "Rice");
        f.fat = "-0.1".into();
        assert!(validate_ingredient(&f).is_err());
        f.fat = "1e999".into();
        assert!(validate_ingredient(&f).is_err());
        f.fat = "0".into();
        f.name = " ".into();
        assert!(validate_ingredient(&f).is_err());
    }

    #[test]
    fn usda_key_resolution() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let key = |env: &str| usda_key(&c, env).unwrap();
        let demo = (KeySource::Demo, "DEMO_KEY".to_string());
        assert_eq!(key(""), demo);
        assert_eq!(key("  "), demo);
        assert_eq!(key(" envkey "), (KeySource::Env, "envkey".into()));

        // A saved key wins over the environment, an empty one is skipped.
        db::set_setting(&c, USDA_KEY_SETTING, "").unwrap();
        assert_eq!(key("envkey"), (KeySource::Env, "envkey".into()));
        assert_eq!(key(""), demo);
        db::set_setting(&c, USDA_KEY_SETTING, "saved1").unwrap();
        assert_eq!(key("envkey"), (KeySource::Saved, "saved1".into()));
        assert_eq!(key(""), (KeySource::Saved, "saved1".into()));

        // Removing it falls back again, and the change is seen at once (nothing is cached).
        db::delete_setting(&c, USDA_KEY_SETTING).unwrap();
        assert_eq!(key("envkey"), (KeySource::Env, "envkey".into()));
        assert_eq!(key(""), demo);
    }

    #[test]
    fn api_key_validation() {
        let forty = "0123456789abcdefABCDEF0123456789abcdefAB";
        assert_eq!(validate_api_key(forty).unwrap(), forty);
        assert_eq!(validate_api_key("  abc123\r\n").unwrap(), "abc123");
        assert!(validate_api_key(&"a".repeat(100)).is_ok());
        for bad in [
            "",
            "  ",
            "abc!",
            "a b",
            "ab-cd",
            "key\nkey",
            "k\u{e9}y",
            "\u{661}\u{662}",
            &"a".repeat(101),
        ] {
            assert!(validate_api_key(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn key_masking() {
        assert_eq!(
            mask_key("0123456789abcdefmRtX"),
            "\u{2022}\u{2022}\u{2022}\u{2022}mRtX"
        );
        assert_eq!(mask_key("abcde"), "\u{2022}\u{2022}\u{2022}\u{2022}bcde");
        // Short keys show nothing, not even their last characters.
        for short in ["", "a", "abc", "abcd"] {
            assert_eq!(
                mask_key(short),
                "\u{2022}\u{2022}\u{2022}\u{2022}",
                "{short:?}"
            );
        }
        assert_eq!(
            mask_key("k\u{e9}y\u{e9}\u{e9}"),
            "\u{2022}\u{2022}\u{2022}\u{2022}\u{e9}y\u{e9}\u{e9}"
        ); // counts characters, not bytes
    }

    #[test]
    fn dotenv_line_parsing() {
        for (line, want) in [
            ("A=b", Some(("A", "b"))),
            ("  A = b  ", Some(("A", "b"))),
            ("A=b=c", Some(("A", "b=c"))), // split on the first =
            ("A=", Some(("A", ""))),
            (r#"A="b c""#, Some(("A", "b c"))),
            ("A='b c'", Some(("A", "b c"))),
            (r#"A= " b ""#, Some(("A", " b "))), // quotes keep inner spaces
            (r#"A="b'"#, Some(("A", r#""b'"#))), // mismatched quotes stay
            (r#"A=""#, Some(("A", r#"""#))),
            (r#"A="'b'""#, Some(("A", "'b'"))), // only one pair is stripped
            ("", None),
            ("   ", None),
            ("# A=b", None),
            ("  #A=b", None),
            ("no equals sign", None),
            ("=b", None),
            ("A=b\0", None),
        ] {
            assert_eq!(parse_env_line(line), want, "{line:?}");
        }
    }

    #[test]
    fn recipe_list_by_folder_unfiled_and_favorites() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let milk = Ingredient {
            id: 0,
            name: "Milk".into(),
            kcal: 60.0,
            protein: 3.0,
            fat: 3.0,
            carbs: 5.0,
            allergens: vec!["milk"],
        };
        let milk_id = db::save_ingredient(&c, None, &milk).unwrap();
        let (breakfast, dinners) = (
            db::create_folder(&c, "Breakfast").unwrap(),
            db::create_folder(&c, "Dinners").unwrap(),
        );
        let mk = |title: &str, folder_id: Option<i64>, with_milk: bool| {
            let items = if with_milk {
                vec![(milk_id, 100.0, "g".to_string())]
            } else {
                vec![]
            };
            db::save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    servings: 1,
                    steps: String::new(),
                    folder_id,
                    items,
                },
            )
            .unwrap()
        };
        mk("Porridge", Some(breakfast), true);
        let toast = mk("Toast", Some(breakfast), false);
        mk("Stew", Some(dinners), false);
        mk("Soup", None, true);
        let salad = mk("Salad", None, false);
        db::toggle_favorite(&c, toast).unwrap();
        db::toggle_favorite(&c, salad).unwrap();

        let titles = |q: &str, scope: Scope, free_of: &[&str]| -> Vec<String> {
            recipe_cards(&c, q, scope, free_of)
                .unwrap()
                .into_iter()
                .map(|card| card.recipe.title)
                .collect()
        };
        assert_eq!(
            titles("", Scope::All, &[]),
            ["Salad", "Toast", "Porridge", "Soup", "Stew"]
        );
        assert_eq!(
            titles("", Scope::Folder(breakfast), &[]),
            ["Toast", "Porridge"]
        );
        assert_eq!(titles("", Scope::Folder(dinners), &[]), ["Stew"]);
        assert_eq!(titles("", Scope::Unfiled, &[]), ["Salad", "Soup"]);
        assert_eq!(titles("", Scope::Favorites, &[]), ["Salad", "Toast"]);
        // Search and allergen filter apply inside a scope.
        assert_eq!(
            titles("o", Scope::Folder(breakfast), &[]),
            ["Toast", "Porridge"]
        );
        assert_eq!(titles("por", Scope::Folder(breakfast), &[]), ["Porridge"]);
        assert!(titles("por", Scope::Folder(dinners), &[]).is_empty());
        assert_eq!(titles("", Scope::Folder(breakfast), &["milk"]), ["Toast"]);
        assert_eq!(titles("", Scope::Unfiled, &["milk"]), ["Salad"]);
        assert!(titles("", Scope::Folder(999), &[]).is_empty());

        // The scope comes from the query string: folder wins over fav, junk shows everything.
        let scope = |q: &[(&str, &str)]| parse_scope(&pairs(q));
        assert_eq!(scope(&[]), Scope::All);
        assert_eq!(scope(&[("fav", "1")]), Scope::Favorites);
        assert_eq!(scope(&[("fav", "0")]), Scope::All);
        assert_eq!(scope(&[("folder", "unfiled")]), Scope::Unfiled);
        assert_eq!(scope(&[("folder", "7")]), Scope::Folder(7));
        assert_eq!(scope(&[("folder", "7"), ("fav", "1")]), Scope::Folder(7));
        assert_eq!(scope(&[("folder", "abc")]), Scope::All);
        assert_eq!(scope(&[("folder", "")]), Scope::All);
    }

    #[test]
    fn folder_name_validation() {
        assert_eq!(validate_folder_name("  Baking "), Ok("Baking".to_string()));
        assert_eq!(
            validate_folder_name("Caf\u{e9} \u{1f370}").unwrap(),
            "Caf\u{e9} \u{1f370}"
        );
        let exactly_max = "a".repeat(FOLDER_NAME_MAX);
        assert_eq!(validate_folder_name(&exactly_max), Ok(exactly_max));
        for bad in [
            "",
            "   ",
            "\t\n",
            &"a".repeat(FOLDER_NAME_MAX + 1),
            "a\nb",
            "a\0b",
        ] {
            assert!(validate_folder_name(bad).is_err(), "{bad:?}");
        }
        // The limit counts characters, not bytes.
        assert!(validate_folder_name(&"\u{e9}".repeat(FOLDER_NAME_MAX)).is_ok());
        assert!(duplicate_folder("Baking").contains("Baking"));
    }

    #[test]
    fn folder_names_are_unique_case_insensitively_in_the_database() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        assert!(db::create_folder(&c, "Baking").is_ok());
        for dup in ["Baking", "baking", "BAKING"] {
            assert!(
                db::is_constraint(&db::create_folder(&c, dup).unwrap_err()),
                "{dup}"
            );
        }
    }

    #[test]
    fn folder_ids_in_forms() {
        assert_eq!(parse_folder_id(""), Ok(None));
        assert_eq!(parse_folder_id("  "), Ok(None));
        assert_eq!(parse_folder_id("12"), Ok(Some(12)));
        assert!(parse_folder_id("x").is_err());
        assert!(parse_folder_id("1.5").is_err());

        let ok = [("title", "T"), ("servings", "2"), ("folder_id", "3")];
        assert_eq!(
            validate_recipe(&parse_recipe_form(pairs(&ok)))
                .unwrap()
                .folder_id,
            Some(3)
        );
        let unfiled = [("title", "T"), ("servings", "2"), ("folder_id", "")];
        assert_eq!(
            validate_recipe(&parse_recipe_form(pairs(&unfiled)))
                .unwrap()
                .folder_id,
            None
        );
        assert_eq!(
            validate_recipe(&parse_recipe_form(pairs(&[
                ("title", "T"),
                ("servings", "2")
            ])))
            .unwrap()
            .folder_id,
            None
        );
        let bad = [("title", "T"), ("servings", "2"), ("folder_id", "abc")];
        assert!(validate_recipe(&parse_recipe_form(pairs(&bad))).is_err());
    }

    #[test]
    fn appearance_form_allowlist_and_back_redirect() {
        // The settings form and the theme toggle send these fields.
        let ok = prefs::parse_update(&pairs(&[("theme", "dark"), ("back", "/?folder=1")])).unwrap();
        assert_eq!(ok.theme, Some("dark"));
        assert!(
            prefs::parse_update(&pairs(&[("theme", "dark"), ("text_size", "gigantic")])).is_err()
        );
        assert_eq!(prefs::local_path("/?folder=1"), Some("/?folder=1"));
        assert_eq!(prefs::local_path("//evil.com"), None);
        assert_eq!(prefs::local_path("https://evil.com/"), None);
    }
}
