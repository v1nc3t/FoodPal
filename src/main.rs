mod auth;
mod db;
mod nutrition;
mod prefs;
mod shopping;
mod views;

use axum::{
    Form, Json, Router,
    Extension,
    extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Multipart, Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use db::{Ingredient, Line, RecipeInput, Scope};
use maud::Html;
use rusqlite::Connection;
use serde::Deserialize;
use auth::Account;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use views::{Card, Flash, IngredientForm, ListQuery, RecipeForm, RowForm, Shell};

#[derive(Clone)]
struct AppState {
    db: Arc<Mutex<Connection>>,
    http: reqwest::Client,
    auth: Arc<auth::Auth>,
    proxies: Arc<auth::TrustedProxies>,
}

impl AppState {
    fn db(&self) -> MutexGuard<'_, Connection> {
        // A poisoned lock only means another handler panicked; the connection is still fine.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What every page needs around its content: the person's appearance, folders and counts for the sidebar.
    fn shell(&self, back: &str, user: Option<Account>) -> rusqlite::Result<Shell> {
        let c = self.db();
        Ok(Shell {
            prefs: prefs::load(&c, user.as_ref().map(|u| u.id))?,
            folders: db::folders(&c)?,
            counts: db::counts(&c)?,
            back: back.into(),
            user,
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
            _ => "/",
        };
        Ok(s.shell(back, parts.extensions.get::<Account>().cloned())?)
    }
}

enum AppError {
    NotFound,
    /// Only an admin may do this.
    Forbidden,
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
            AppError::Forbidden => (
                StatusCode::FORBIDDEN,
                "Admins only",
                "Only an admin can do that. Ask the person who runs FoodPal.".to_string(),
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
    let user = req.extensions().get::<Account>().cloned();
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
                StatusCode::PAYLOAD_TOO_LARGE => (
                    "Request too large",
                    "That request was too large for FoodPal to accept.",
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
    // Signed-out visitors (sign-in and setup pages, assets) get a page without folders or counts: those are data too.
    let sh = match user {
        Some(u) => s.shell("/", Some(u)).unwrap_or_else(|_| Shell::plain()),
        None => Shell::plain(),
    };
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
        .route("/login", get(login_page).post(login))
        .route("/logout", post(logout))
        .route("/setup", get(setup_page).post(setup))
        .route("/forgot-password", get(forgot_password_page))
        .route("/recipes", post(create_recipe))
        .route("/recipes/new", get(new_recipe))
        .route("/recipes/{id}", get(show_recipe).post(update_recipe))
        .route("/recipes/{id}/edit", get(edit_recipe))
        .route("/recipes/{id}/delete", post(delete_recipe))
        .route("/recipes/{id}/favorite", post(toggle_favorite))
        .route("/recipes/{id}/clone", post(clone_recipe))
        .route("/recipes/{id}/move", post(move_recipe))
        .route("/recipes/{id}/shop", post(shop_recipe))
        .route(
            "/recipes/{id}/photo",
            get(show_photo)
                .post(upload_photo)
                .layer(DefaultBodyLimit::max(PHOTO_BODY_LIMIT)),
        )
        .route("/recipes/{id}/photo/delete", post(delete_photo))
        .route("/shopping", get(shopping_page).post(add_shopping_item))
        .route("/shopping/clear-checked", post(clear_checked))
        .route("/shopping/clear-all", post(clear_all))
        .route("/shopping/{id}/check", post(check_shopping_item))
        .route("/shopping/{id}/delete", post(delete_shopping_item))
        .route("/folders", post(create_folder))
        .route("/folders/new", get(new_folder))
        .route("/folders/{id}", post(rename_folder))
        .route("/folders/{id}/delete", post(delete_folder))
        .route("/ingredients", get(ingredients).post(create_ingredient))
        .route("/ingredients/new", get(new_ingredient))
        .route("/ingredients/{id}", post(update_ingredient))
        .route("/ingredients/{id}/edit", get(edit_ingredient))
        .route("/ingredients/{id}/delete", post(delete_ingredient))
        .route("/settings", get(settings))
        .route("/settings/appearance", post(save_appearance))
        .route("/settings/password", post(change_password))
        .route("/settings/people", post(add_person))
        .route("/settings/people/{id}/password", post(reset_person_password))
        .route("/settings/people/{id}/delete", post(remove_person))
        .route("/settings/backup", get(backup))
        .route("/api/ingredients", get(api_ingredients))
        .route("/api/lookup", get(lookup))
        .route("/api/barcode/{code}", get(barcode))
        .fallback(|| async { AppError::NotFound })
        .layer(middleware::from_fn_with_state(state.clone(), error_pages))
        // A visitor who is not signed in never reaches a handler or the database.
        .layer(middleware::from_fn_with_state(state.clone(), gate))
        .layer(middleware::from_fn(time_limit))
        // Outermost, so every answer has them, the gate's redirects included.
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

const USAGE: &str = "Usage:
  foodpal                            start the server
  foodpal reset-password <username>  give an account a new random password (prints it)";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    load_dotenv();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {}
        ["reset-password", username] => return reset_password(username),
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
            return Ok(());
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

/// An environment variable, or None if it is unset or empty (`FOODPAL_DB=` in a `.env` file means "not set").
fn env_opt(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn env_or(name: &str, default: &str) -> String {
    env_opt(name).unwrap_or_else(|| default.into())
}

/// The database file: `FOODPAL_DB` if set, otherwise one fixed file per user, so that starting FoodPal from another
/// folder never opens a new, empty database: `$XDG_DATA_HOME/foodpal/foodpal.db` (if that is an absolute path) or
/// `<home>/.local/share/foodpal/foodpal.db`. Without a home directory it is `foodpal.db` in `cwd`.
fn db_path(foodpal_db: Option<&str>, xdg_data_home: Option<&str>, home: Option<&std::path::Path>, cwd: &std::path::Path) -> PathBuf {
    if let Some(path) = foodpal_db {
        return path.into();
    }
    let data_home = xdg_data_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".local/share")));
    data_home.map_or_else(|| cwd.join("foodpal.db"), |d| d.join("foodpal").join("foodpal.db"))
}

/// Prepares the default database: creates its folder and, if it does not exist yet, copies the `foodpal.db` from `cwd`
/// (where older versions kept it) to `path`. The copy is made under a temporary name and renamed, so a failure never
/// leaves a half-copied database behind, and the old file is only read. Returns the old file if it was copied.
fn prepare_default_db(path: &std::path::Path, cwd: &std::path::Path) -> std::io::Result<Option<PathBuf>> {
    if let Some(dir) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700); // only for folders it creates
        builder.create(dir).map_err(|e| std::io::Error::other(format!("could not create {}: {e}", dir.display())))?;
    }
    let old = cwd.join("foodpal.db");
    if path.exists() || !old.is_file() {
        return Ok(None);
    }
    let tmp = path.with_extension("db.copying");
    let _ = std::fs::remove_file(&tmp); // left behind by an earlier attempt that was killed
    db::copy_database(&old, &tmp)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            std::io::Error::other(format!("could not copy {} to {}: {e}", old.display(), path.display()))
        })?;
    Ok(Some(old))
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

/// The database file (see `db_path`), with the default one prepared.
fn database_path() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let explicit = env_opt("FOODPAL_DB");
    let cwd = std::env::current_dir()?;
    let path = db_path(explicit.as_deref(), env_opt("XDG_DATA_HOME").as_deref(), std::env::home_dir().as_deref(), &cwd);
    if explicit.is_none()
        && let Some(old) = prepare_default_db(&path, &cwd).map_err(|e| e.to_string())?
    {
        println!("Copied {} to {}. The old file is no longer used.", old.display(), path.display());
    }
    Ok(cwd.join(path))
}

/// `foodpal reset-password <username>`: for when nobody can sign in as an admin any more. Sets a new random password,
/// prints it and signs that account out everywhere. Works while the server is running.
fn reset_password(username: &str) -> Result<(), Box<dyn std::error::Error>> {
    let c = db::open(&database_path()?)?;
    let Some((account, _)) = auth::login_record(&c, username.trim())? else {
        let names: Vec<String> = auth::accounts(&c)?.into_iter().map(|a| a.username).collect();
        let list = if names.is_empty() { "none yet; start FoodPal to create the first one".to_string() } else { names.join(", ") };
        return Err(format!("no account named \"{username}\". Accounts: {list}").into());
    };
    let password = auth::random_code(16)?;
    auth::set_password(&c, account.id, &auth::hash_password(&password)?, None)?;
    println!("New password for {}: {password}", account.username);
    println!("Sign in with it, then choose your own under Settings > Account.");
    Ok(())
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = database_path()?;
    let addr = env_or("FOODPAL_ADDR", "0.0.0.0:8080");
    let conn = db::open(&path)?;
    let auth = auth::Auth::new(auth::account_count(&conn)? == 0)?;
    let proxies = auth::TrustedProxies::parse(&env_opt("FOODPAL_TRUSTED_PROXIES").unwrap_or_default())?;
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        http: nutrition::client()?,
        auth: Arc::new(auth),
        proxies: Arc::new(proxies),
    };
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("FoodPal listening on http://{addr} (database: {})", path.display());
    if !state.proxies.is_empty() {
        println!("Sign-in limits use the visitor address from X-Forwarded-For when the request comes from FOODPAL_TRUSTED_PROXIES.");
    }
    if env_opt("FOODPAL_PASSWORD").is_some() {
        println!("FOODPAL_PASSWORD is no longer used: everyone signs in with their own account. You can remove it.");
    }
    if let Some(code) = state.auth.setup_code() {
        println!("No accounts yet. Open FoodPal in your browser and enter this setup code to create the admin account: {code}");
    }
    axum::serve(listener, app(state).into_make_service_with_connect_info::<SocketAddr>()).await?;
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
    /// Set by the redirect after "Add to shopping list": how many ingredients went onto the list.
    // shortcut: the notice is driven by the URL, so anyone can make the page claim "Added 5 items"; it only changes that line of text.
    added: Option<String>,
}

/// A number of servings from a form or the query string: a whole number from 1 up. Anything else is ignored,
/// which makes the page fall back to the recipe's own servings.
/// Servings are a whole number from 1 to 1000.
const SERVINGS_MAX: i64 = 1000;

fn parse_servings(raw: Option<&str>) -> Option<i64> {
    raw.and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|n| (1..=SERVINGS_MAX).contains(n))
}

/// Characters no name or text needs: control characters (`allow` lists the ones a field keeps, such as `\n`) and the
/// invisible marks that flip the direction of text, which can make shown text read differently from what is stored.
fn has_unsafe_char(text: &str, allow: &[char]) -> bool {
    text.chars().any(|c| {
        (c.is_control() && !allow.contains(&c)) || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

async fn show_recipe(
    State(s): State<AppState>,
    sh: Shell,
    Path(id): Path<i64>,
    Query(sc): Query<Scale>,
) -> Res<Html> {
    let added = sc
        .added
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|n| (0..=10_000).contains(n))
        .map(Flash::Added);
    view_page(&s, &sh, id, parse_servings(sc.servings.as_deref()), added)
}

/// The recipe page at `servings` (None: the recipe's own).
fn view_page(
    s: &AppState,
    sh: &Shell,
    id: i64,
    servings: Option<i64>,
    flash: Option<Flash>,
) -> Res<Html> {
    let c = s.db();
    let r = db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    let items = db::items(&c, id)?;
    let n = servings.unwrap_or(r.servings);
    Ok(views::recipe(
        sh,
        &r,
        &items,
        n,
        &db::recipe_allergens(&items),
        flash,
    ))
}

#[derive(Deserialize)]
struct ShopForm {
    servings: Option<String>,
}

/// Puts the recipe's ingredients, scaled to the servings on screen, on the shopping list.
async fn shop_recipe(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Form(f): Form<ShopForm>,
) -> Res {
    let c = s.db();
    let r = db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    let n = parse_servings(f.servings.as_deref()).unwrap_or(r.servings);
    let lines: Vec<db::ShopLine> = db::items(&c, id)?
        .iter()
        .map(|i| db::ShopLine {
            ingredient_id: i.ingredient.id,
            name: i.ingredient.name.clone(),
            quantity: nutrition::scale(i.quantity, r.servings, n),
            unit: i.unit.clone(),
        })
        .collect();
    db::add_to_shopping(&c, &lines)?;
    redirect(&format!("/recipes/{id}?servings={n}&added={}", lines.len()))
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
        None,
    ))
}

async fn edit_recipe(State(s): State<AppState>, sh: Shell, Path(id): Path<i64>) -> Res<Html> {
    edit_page(&s, &sh, id, None)
}

/// The edit form for a saved recipe, with its photo card; `error` is shown above the form.
fn edit_page(s: &AppState, sh: &Shell, id: i64, error: Option<&str>) -> Res<Html> {
    let c = s.db();
    let r = db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    let form = RecipeForm::from_db(&r, &db::items(&c, id)?);
    let ings = db::ingredients(&c, "")?;
    Ok(views::recipe_form(
        sh,
        &format!("/recipes/{id}"),
        "Edit recipe",
        &form,
        &ings,
        error,
        Some((id, r.photo_version)),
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
    let existing = match id {
        Some(id) => Some(db::recipe(&c, id)?.ok_or(AppError::NotFound)?),
        None => None,
    };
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
        existing.map(|r| (r.id, r.photo_version)),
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

/// Repeated `ingredient_id` / `quantity` / `unit` / `note` fields arrive in row order, so zip them back into rows;
/// repeated `step` fields arrive in block order.
/// A form without `note` fields (an older page) just has no notes.
/// Reads the recipe form. Repeated fields are kept only up to a little over their limits, so a form with thousands of
/// rows is refused by validation without ever being rendered back in full.
fn parse_recipe_form(fields: Vec<(String, String)>) -> RecipeForm {
    let mut f = RecipeForm::default();
    let (mut ids, mut quantities, mut units, mut notes) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let push = |list: &mut Vec<String>, v: String, max: usize| {
        if list.len() <= max {
            list.push(v);
        }
    };
    for (k, v) in fields {
        match k.as_str() {
            "title" => f.title = v,
            "servings" => f.servings = v,
            "step" => push(&mut f.steps, v, 2 * STEPS_MAX), // room for empty blocks, which are dropped
            "ingredient_id" => push(&mut ids, v, ROWS_MAX + 10), // room for untouched rows, which are skipped
            "quantity" => push(&mut quantities, v, ROWS_MAX + 10),
            "unit" => push(&mut units, v, ROWS_MAX + 10),
            "note" => push(&mut notes, v, ROWS_MAX + 10),
            "folder_id" => f.folder_id = v,
            "description" => f.description = v,
            "prep_minutes" => f.prep_minutes = v,
            "cook_minutes" => f.cook_minutes = v,
            "source_url" => f.source_url = v,
            _ => {}
        }
    }
    f.rows = ids
        .into_iter()
        .zip(quantities)
        .zip(units)
        .enumerate()
        .map(|(n, ((ingredient_id, quantity), unit))| RowForm {
            ingredient_id,
            quantity,
            unit,
            note: notes.get(n).cloned().unwrap_or_default(),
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

const STEPS_MAX: usize = 100;
const ROWS_MAX: usize = 200;
/// Recipe titles and ingredient names (the forms say the same with maxlength).
const NAME_MAX: usize = 200;
const STEP_MAX: usize = 5000;
const DESCRIPTION_MAX: usize = 500;
const NOTE_MAX: usize = 100;
const SOURCE_URL_MAX: usize = 500;
const MINUTES_MAX: i64 = 24 * 60;

/// The description keeps its line breaks (as `\n`) but no other control characters.
fn validate_description(raw: &str) -> Result<String, String> {
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    if text.chars().count() > DESCRIPTION_MAX {
        return Err(format!(
            "The description has at most {DESCRIPTION_MAX} characters."
        ));
    }
    if has_unsafe_char(text, &['\n']) {
        return Err("The description cannot contain control characters.".into());
    }
    Ok(text.to_string())
}

/// Each step keeps its line breaks (as `\n`) but loses trailing spaces and surrounding blank lines; empty steps are dropped.
fn validate_steps(raw: &[String]) -> Result<Vec<String>, String> {
    let mut steps = Vec::new();
    for (n, s) in raw.iter().enumerate() {
        let text = s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " ");
        let text = text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
        let text = text.trim();
        if text.chars().count() > STEP_MAX {
            return Err(format!("Step {} has more than {STEP_MAX} characters. Split it into two steps.", n + 1));
        }
        if has_unsafe_char(text, &['\n']) {
            return Err(format!("Step {} cannot contain control characters.", n + 1));
        }
        if !text.is_empty() {
            steps.push(text.to_string());
        }
    }
    if steps.len() > STEPS_MAX {
        return Err(format!("A recipe has at most {STEPS_MAX} steps."));
    }
    Ok(steps)
}

/// An optional whole number of minutes, 0 to 24 hours; empty means "not set".
fn validate_minutes(raw: &str, label: &str) -> Result<Option<i64>, String> {
    match raw.trim() {
        "" => Ok(None),
        v => v
            .parse::<i64>()
            .ok()
            .filter(|m| (0..=MINUTES_MAX).contains(m))
            .map(Some)
            .ok_or_else(|| format!("{label} must be a whole number of minutes, 0 to {MINUTES_MAX}.")),
    }
}

/// Empty, or a web address that starts with http:// or https:// and names a host. Anything else (javascript:, data:, ftp:)
/// is refused, since the address is shown as a link.
fn validate_source_url(raw: &str) -> Result<String, String> {
    let url = raw.trim();
    if url.is_empty() {
        return Ok(String::new());
    }
    if url.chars().count() > SOURCE_URL_MAX {
        return Err(format!("The source address has at most {SOURCE_URL_MAX} characters."));
    }
    match views::url_host(url) {
        Some(_) => Ok(url.to_string()),
        None => Err("The source must be a web address starting with http:// or https://.".into()),
    }
}

fn validate_note(raw: &str) -> Result<String, String> {
    let note = raw.trim();
    if note.chars().count() > NOTE_MAX {
        return Err(format!("Ingredient notes have at most {NOTE_MAX} characters."));
    }
    if has_unsafe_char(note, &[]) {
        return Err("Ingredient notes cannot contain control characters.".into());
    }
    Ok(note.to_string())
}

/// A one-line name: required, at most `NAME_MAX` characters, no control characters.
fn validate_name(raw: &str, label: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(format!("{label} is required."));
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("{label} has at most {NAME_MAX} characters."));
    }
    if has_unsafe_char(name, &[]) {
        return Err(format!("{label} cannot contain control characters."));
    }
    Ok(name.to_string())
}

fn validate_recipe(f: &RecipeForm) -> Result<RecipeInput, String> {
    let title = validate_name(&f.title, "Title")?;
    let servings = parse_servings(Some(&f.servings)).ok_or("Servings must be a whole number from 1 to 1000.")?;
    let folder_id = parse_folder_id(&f.folder_id)?;
    let description = validate_description(&f.description)?;
    let prep_minutes = validate_minutes(&f.prep_minutes, "Prep time")?;
    let cook_minutes = validate_minutes(&f.cook_minutes, "Cook time")?;
    let source_url = validate_source_url(&f.source_url)?;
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
        items.push(Line {
            ingredient_id: id,
            quantity,
            unit: r.unit.clone(),
            note: validate_note(&r.note)?,
        });
    }
    if items.len() > ROWS_MAX {
        return Err(format!("A recipe has at most {ROWS_MAX} ingredients."));
    }
    Ok(RecipeInput {
        title,
        servings,
        steps: validate_steps(&f.steps)?,
        folder_id,
        description,
        prep_minutes,
        cook_minutes,
        source_url,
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
    if has_unsafe_char(name, &[]) {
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

// ---------- photos ----------

const PHOTO_MAX: usize = 5 * 1024 * 1024;
/// A little above the photo limit: the multipart framing and the other fields come on top of the file.
const PHOTO_BODY_LIMIT: usize = PHOTO_MAX + 64 * 1024;
const _: () = assert!(PHOTO_BODY_LIMIT > PHOTO_MAX);
/// The only types a photo is stored and served as.
const IMAGE_TYPES: [&str; 3] = ["image/jpeg", "image/png", "image/webp"];

/// The image type from the first bytes of the file: JPEG, PNG or WebP, and nothing else (no SVG, no GIF).
/// What the browser claims about the file is never used.
fn sniff_image(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Where the photo forms live, so the person comes back to the page they were on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PhotoPage {
    View,
    Edit,
}

impl PhotoPage {
    fn from_field(v: &str) -> PhotoPage {
        if v == "edit" { PhotoPage::Edit } else { PhotoPage::View }
    }

    fn path(self, id: i64) -> String {
        match self {
            PhotoPage::View => format!("/recipes/{id}"),
            PhotoPage::Edit => format!("/recipes/{id}/edit"),
        }
    }
}

/// An upload that was turned down: the status to answer with and what to tell the person.
struct Refused(StatusCode, String);

fn too_large() -> Refused {
    Refused(
        StatusCode::PAYLOAD_TOO_LARGE,
        format!("That photo is larger than {} MB. Choose a smaller one.", PHOTO_MAX >> 20),
    )
}

fn unreadable(e: &axum::extract::multipart::MultipartError) -> Refused {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        too_large()
    } else {
        Refused(StatusCode::BAD_REQUEST, "The upload could not be read. Please try again.".into())
    }
}

/// Checks the bytes of an uploaded photo and returns its type.
fn check_photo(data: &[u8]) -> Result<&'static str, Refused> {
    if data.is_empty() {
        return Err(Refused(StatusCode::BAD_REQUEST, "Choose a photo first.".into()));
    }
    if data.len() > PHOTO_MAX {
        return Err(too_large());
    }
    sniff_image(data).ok_or_else(|| {
        Refused(
            StatusCode::BAD_REQUEST,
            "That file is not a JPEG, PNG or WebP image.".into(),
        )
    })
}

/// Reads the multipart form: the `photo` file and the `from` page marker, in whatever order they arrive.
async fn read_upload(mp: &mut Multipart, page: &mut PhotoPage) -> Result<Vec<u8>, Refused> {
    let mut file = Vec::new();
    while let Some(field) = mp.next_field().await.map_err(|e| unreadable(&e))? {
        match field.name() {
            Some("from") => *page = PhotoPage::from_field(&field.text().await.map_err(|e| unreadable(&e))?),
            Some("photo") => file = field.bytes().await.map_err(|e| unreadable(&e))?.to_vec(),
            _ => {}
        }
    }
    Ok(file)
}

/// What the page's script gets back after a photo change: the new version (None: no photo any more).
fn photo_json(c: &Connection, id: i64) -> Res {
    let version = db::recipe(c, id)?.and_then(|r| r.photo_version);
    Ok(Json(serde_json::json!({ "version": version })).into_response())
}

/// Stores the photo. A form post answers with a redirect back to the page it came from; the edit page's script
/// (it sends `X-Requested-With`) gets JSON instead and stays where it is.
async fn upload_photo(
    State(s): State<AppState>,
    sh: Shell,
    headers: HeaderMap,
    Path(id): Path<i64>,
    mut mp: Multipart,
) -> Res {
    db::recipe(&s.db(), id)?.ok_or(AppError::NotFound)?;
    let script = headers.contains_key("x-requested-with");
    let mut page = PhotoPage::View;
    let upload = match read_upload(&mut mp, &mut page).await {
        Ok(data) => check_photo(&data).map(|mime| (mime, data)),
        Err(e) => Err(e),
    };
    match upload {
        Ok((mime, data)) => {
            let c = s.db();
            if !db::set_photo(&c, id, mime, &data)? {
                return Err(AppError::NotFound);
            }
            if script { photo_json(&c, id) } else { redirect(&page.path(id)) }
        }
        Err(Refused(status, message)) if script => {
            Ok((status, Json(serde_json::json!({ "error": message }))).into_response())
        }
        // The page they came from again, with the reason above it.
        Err(Refused(status, message)) => {
            let html = match page {
                PhotoPage::Edit => edit_page(&s, &sh, id, Some(&message))?,
                PhotoPage::View => view_page(&s, &sh, id, None, Some(Flash::Error(&message)))?,
            };
            Ok((status, html).into_response())
        }
    }
}

async fn show_photo(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    let (mime, data) = db::photo(&s.db(), id)?.ok_or(AppError::NotFound)?;
    // The stored type was checked on the way in; check again so a hand-edited database cannot make this serve HTML.
    let mime = IMAGE_TYPES
        .into_iter()
        .find(|m| *m == mime)
        .ok_or(AppError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // The URL carries the photo's version, so a changed photo is a new URL and this one never goes stale.
            // private: only for this browser, never a shared cache (the photo is behind the sign-in).
            (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
        ],
        data,
    )
        .into_response())
}

#[derive(Deserialize)]
struct FromForm {
    #[serde(default)]
    from: String,
}

async fn delete_photo(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Form(f): Form<FromForm>,
) -> Res {
    let c = s.db();
    db::recipe(&c, id)?.ok_or(AppError::NotFound)?;
    db::delete_photo(&c, id)?;
    if headers.contains_key("x-requested-with") {
        photo_json(&c, id)
    } else {
        redirect(&PhotoPage::from_field(&f.from).path(id))
    }
}

// ---------- shopping list ----------

const SHOPPING_NAME_MAX: usize = 200;

fn validate_shopping_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Enter what you need to buy.".into());
    }
    if name.chars().count() > SHOPPING_NAME_MAX {
        return Err(format!("Items have at most {SHOPPING_NAME_MAX} characters."));
    }
    if has_unsafe_char(name, &[]) {
        return Err("Items cannot contain control characters.".into());
    }
    Ok(name.to_string())
}

async fn shopping_page(State(s): State<AppState>, sh: Shell) -> Res<Html> {
    Ok(views::shopping_list(&sh, &db::shopping_items(&s.db())?, None, ""))
}

#[derive(Deserialize)]
struct ItemForm {
    #[serde(default)]
    name: String,
}

async fn add_shopping_item(
    State(s): State<AppState>,
    sh: Shell,
    Form(f): Form<ItemForm>,
) -> Res {
    let c = s.db();
    match validate_shopping_name(&f.name) {
        Ok(name) => {
            db::add_custom_shopping_item(&c, &name)?;
            // The fragment lets the page put the cursor back in the box, ready for the next item.
            redirect("/shopping#add")
        }
        Err(e) => {
            let page = views::shopping_list(&sh, &db::shopping_items(&c)?, Some(&e), &f.name);
            Ok((StatusCode::BAD_REQUEST, page).into_response())
        }
    }
}

#[derive(Deserialize)]
struct CheckForm {
    #[serde(default)]
    checked: String,
}

/// Ticks an item off (`checked=1`) or puts it back (`checked=0`). The page's script asks with `X-Requested-With`
/// and gets a bare 204; a plain form post gets the list page back.
async fn check_shopping_item(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Form(f): Form<CheckForm>,
) -> Res {
    if !db::set_shopping_checked(&s.db(), id, f.checked == "1")? {
        return Err(AppError::NotFound);
    }
    if headers.contains_key("x-requested-with") {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        redirect("/shopping")
    }
}

async fn delete_shopping_item(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    db::delete_shopping_item(&s.db(), id)?;
    redirect("/shopping")
}

async fn clear_checked(State(s): State<AppState>) -> Res {
    db::clear_shopping(&s.db(), true)?;
    redirect("/shopping")
}

async fn clear_all(State(s): State<AppState>) -> Res {
    db::clear_shopping(&s.db(), false)?;
    redirect("/shopping")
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
            "grams_per_piece" => f.grams_per_piece = v.clone(),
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

const PIECE_WEIGHT_MAX: f64 = 10_000.0;

/// Optional weight of one piece in grams: above 0 and at most 10,000; empty means "not set".
fn validate_piece_weight(raw: &str) -> Result<Option<f64>, String> {
    match raw.trim() {
        "" => Ok(None),
        v => v
            .parse::<f64>()
            .ok()
            .filter(|g| *g > 0.0 && *g <= PIECE_WEIGHT_MAX)
            .map(Some)
            .ok_or_else(|| "Weight of one piece must be a number above 0, at most 10,000 g.".into()),
    }
}

fn validate_ingredient(f: &IngredientForm) -> Result<Ingredient, String> {
    let name = validate_name(&f.name, "Name")?;
    Ok(Ingredient {
        id: 0,
        name,
        kcal: number(&f.kcal, "Calories")?,
        protein: number(&f.protein, "Protein")?,
        fat: number(&f.fat, "Fat")?,
        carbs: number(&f.carbs, "Carbs")?,
        allergens: f.allergens.clone(),
        grams_per_piece: validate_piece_weight(&f.grams_per_piece)?,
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

#[derive(Deserialize)]
struct SettingsQuery {
    #[serde(default)]
    ok: String,
}

async fn settings(State(s): State<AppState>, Extension(me): Extension<Account>, sh: Shell, Query(q): Query<SettingsQuery>) -> Res<Html> {
    // Fixed messages only: nothing from the address is shown.
    let done = match q.ok.as_str() {
        "password" => Some((views::Section::Account, "Your password was changed. Your other devices were signed out.")),
        "added" => Some((views::Section::People, "Added. Give them their username and password; they can change the password under Settings.")),
        "reset" => Some((views::Section::People, "Password set. They were signed out everywhere.")),
        "removed" => Some((views::Section::People, "Removed. They were signed out everywhere.")),
        _ => None,
    };
    let notice = done.map(|(section, text)| views::SettingsNotice { section, error: false, text, draft: String::new() });
    settings_view(&s, &me, &sh, notice)
}

fn settings_view(s: &AppState, me: &Account, sh: &Shell, notice: Option<views::SettingsNotice>) -> Res<Html> {
    let people = if me.admin { auth::accounts(&s.db())? } else { Vec::new() };
    Ok(views::settings(sh, &people, notice.as_ref()))
}

/// The settings page again with an error next to the form in `section` (status 400). `draft` refills the username field.
fn settings_error(s: &AppState, me: &Account, sh: &Shell, section: views::Section, text: &str, draft: &str) -> Res {
    let notice = views::SettingsNotice { section, error: true, text, draft: draft.to_string() };
    Ok((StatusCode::BAD_REQUEST, settings_view(s, me, sh, Some(notice))?).into_response())
}

/// Partial update of the appearance preferences. Any value outside its allowlist rejects the request (nothing is stored);
/// `back` is only followed if it is a local path. Used by the settings form and the sidebar's theme toggle.
async fn save_appearance(
    State(s): State<AppState>,
    Extension(me): Extension<Account>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Res {
    let update = prefs::parse_update(&fields).map_err(AppError::BadRequest)?;
    prefs::save(&s.db(), me.id, &update)?;
    let back = fields
        .iter()
        .rev()
        .find(|(k, _)| k == "back")
        .and_then(|(_, v)| prefs::local_path(v));
    redirect(back.unwrap_or("/settings"))
}

/// A consistent copy of the whole database (recipes, photos, shopping list, settings, accounts) as a file download.
/// Admins only: it holds everyone's password hashes.
async fn backup(State(s): State<AppState>, Extension(me): Extension<Account>) -> Res {
    admin_only(&me)?;
    let (snapshot, date) = {
        let c = s.db();
        (db::snapshot(&c)?, db::today(&c)?)
    };
    // shortcut: the copy is read into memory, not streamed; a database full of photos means a matching allocation.
    let data = std::fs::read(&snapshot.path)?;
    drop(snapshot); // deletes the temp copy; it is also deleted when the read above fails
    Ok((
        [
            (header::CONTENT_TYPE, "application/vnd.sqlite3".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"foodpal-backup-{date}.db\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        data,
    )
        .into_response())
}

// ---------- accounts ----------

/// Where to go after signing in: a path on this site, else the home page.
fn after_login(next: &str) -> &str {
    prefs::local_path(next).unwrap_or("/")
}

fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(auth::token_from_cookies)
}

/// The visitor's address, for the attempt limits: see `auth::TrustedProxies`. Only the last entry counts (the one the
/// proxy added), so a byte the visitor put in front of it cannot make the whole header unreadable.
fn client_ip(s: &AppState, peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    s.proxies.client_ip(peer.ip(), forwarded_for(headers))
}

/// The entries of every `X-Forwarded-For` line, last first, as bytes: a byte a visitor put in front cannot make the
/// entries the proxies added unreadable.
fn forwarded_for(headers: &HeaderMap) -> impl Iterator<Item = &[u8]> {
    headers.get_all("x-forwarded-for").iter().rev().flat_map(|v| v.as_bytes().rsplit(|&b| b == b','))
}

/// Longest a request may take, body included: enough for a photo over a slow line. Nobody can hold a request open to
/// finish it later with rights they lost meanwhile (a removed account, a reset password).
const REQUEST_SECS: u64 = 120;

async fn time_limit(req: Request, next: Next) -> Response {
    match tokio::time::timeout(std::time::Duration::from_secs(REQUEST_SECS), next.run(req)).await {
        Ok(res) => res,
        Err(_) => (StatusCode::REQUEST_TIMEOUT, "The request took too long.").into_response(),
    }
}

/// Behind a reverse proxy that terminates HTTPS, cookies get the Secure flag.
fn over_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

/// False for a request that changes something and was sent by another site (cross-site request forgery). Browsers say
/// where a request comes from in `Sec-Fetch-Site`; older ones only in `Origin`, which must then name this host.
/// Requests with neither (curl, scripts) are not from a browser page and pass: they still need a session.
fn same_origin(method: &Method, headers: &HeaderMap) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    let get = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if let Some(site) = get("sec-fetch-site") {
        return site == "same-origin" || site == "none";
    }
    match get("origin") {
        None => true,
        Some(origin) => {
            let host = origin.split_once("://").map_or("", |(_, h)| h);
            [get("x-forwarded-host"), get(header::HOST.as_str())]
                .into_iter()
                .flatten()
                .any(|h| h.eq_ignore_ascii_case(host))
        }
    }
}

/// Every page needs a signed-in account; only the sign-in page, the setup page and the assets do not. Pages send you to
/// the sign-in page (and back afterwards), the JSON API and the page's own script requests get a 401. While there is no
/// account yet, everything leads to the setup page. The signed-in account goes on the request for the handlers.
async fn gate(State(s): State<AppState>, mut req: Request, next: Next) -> Response {
    if !same_origin(req.method(), req.headers()) {
        return (StatusCode::FORBIDDEN, "Cross-site request refused").into_response();
    }
    let path = req.uri().path();
    if path.starts_with("/assets/") {
        return next.run(req).await;
    }
    let api = path.starts_with("/api/") || req.headers().contains_key("x-requested-with");
    if s.auth.setup_pending() {
        return if path == "/setup" {
            next.run(req).await
        } else if api {
            sign_in_required()
        } else {
            Redirect::to("/setup").into_response()
        };
    }
    if path == "/login" || path == "/setup" || path == "/forgot-password" {
        return next.run(req).await;
    }
    let account = match session_token(req.headers()).map(|t| auth::session_account(&s.db(), t)) {
        Some(Ok(Some(a))) => a,
        Some(Err(e)) => return AppError::from(e).into_response(),
        _ if api => return sign_in_required(),
        _ => {
            // Only a page you were reading is worth coming back to; a POST would land on a page that does not exist.
            let target = match (req.method(), req.uri().path_and_query()) {
                (&Method::GET, Some(pq)) => format!("/login?next={}", views::urlenc(pq.as_str())),
                _ => "/login".to_string(),
            };
            return Redirect::to(&target).into_response();
        }
    };
    req.extensions_mut().insert(account);
    next.run(req).await
}

fn sign_in_required() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Session realm=\"FoodPal\"")],
        Json(serde_json::json!({ "error": "Sign in required" })),
    )
        .into_response()
}

/// Headers that keep the browser strict: scripts and styles only from FoodPal itself (photos may be data and blob
/// previews), no framing by other sites, no guessing of content types, no full addresses sent to other sites.
async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut HeaderMap, name: &'static str, value: &'static str| {
        h.insert(name, header::HeaderValue::from_static(value));
    };
    set(
        h,
        "content-security-policy",
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
         object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
    );
    set(h, "x-content-type-options", "nosniff");
    set(h, "x-frame-options", "DENY");
    set(h, "referrer-policy", "same-origin");
    set(h, "cross-origin-opener-policy", "same-origin");
    res
}

fn admin_only(me: &Account) -> Res<()> {
    if me.admin { Ok(()) } else { Err(AppError::Forbidden) }
}

/// The admin check again, just before a write: the gate read the account when the request arrived, and the body and
/// the hash can take a while. An admin removed or signed out meanwhile writes nothing.
fn still_admin(db: &Connection, headers: &HeaderMap) -> Res<()> {
    match session_token(headers).map(|t| auth::session_account(db, t)).transpose()? {
        Some(Some(a)) if a.admin => Ok(()),
        _ => Err(AppError::Forbidden),
    }
}

/// Starts a session for the account and sends the browser to `to` with its cookie. `hash` is the password hash that
/// was checked; if it changed meanwhile (a reset), no session starts and the browser goes back to sign in.
fn signed_in(s: &AppState, headers: &HeaderMap, account_id: i64, hash: &str, to: &str) -> Res {
    let token = auth::new_token()?;
    if !auth::start_session(&s.db(), account_id, &token, hash)? {
        return redirect("/login");
    }
    Ok((
        [(header::SET_COOKIE, auth::session_cookie(&token, over_https(headers)))],
        Redirect::to(to),
    )
        .into_response())
}

#[derive(Deserialize)]
struct LoginQuery {
    #[serde(default)]
    next: String,
}

async fn login_page(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LoginQuery>,
) -> Res {
    let signed_in = match session_token(&headers) {
        Some(t) => auth::session_account(&s.db(), t)?.is_some(),
        None => false,
    };
    if signed_in {
        return redirect(after_login(&q.next));
    }
    let prefs = prefs::load(&s.db(), None)?;
    Ok(views::login(&prefs, None, "", after_login(&q.next)).into_response())
}

#[derive(Deserialize)]
struct LoginForm {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    next: String,
}

async fn login(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(f): Form<LoginForm>,
) -> Res {
    let username = f.username.trim();
    let refuse = |status: StatusCode, msg: &str| -> Res {
        let prefs = prefs::load(&s.db(), None)?;
        let name: String = username.chars().take(auth::USERNAME_MAX).collect();
        Ok((status, views::login(&prefs, Some(msg), &name, after_login(&f.next))).into_response())
    };
    let keys = auth::attempt_keys(username, client_ip(&s, peer, &headers));
    if let Err(wait) = s.auth.try_attempt(&keys) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, &format!("Too many attempts. Try again in {}.", auth::minutes(wait)));
    }
    let found = if username.len() > auth::USERNAME_MAX || f.password.chars().count() > auth::PASSWORD_MAX {
        None // could never match; still checked against the dummy below, so it takes as long
    } else {
        auth::login_record(&s.db(), username)?
    };
    let (account, hash) = found.unzip();
    match auth::verify_blocking(f.password.clone(), hash.clone()).await {
        Err(busy) => return refuse(StatusCode::SERVICE_UNAVAILABLE, &busy.to_string()),
        Ok(false) => return refuse(StatusCode::FORBIDDEN, "Wrong username or password."),
        Ok(true) => {}
    }
    let (Some(account), Some(hash)) = (account, hash) else {
        return refuse(StatusCode::FORBIDDEN, "Wrong username or password.");
    };
    s.auth.forget(&keys[0].0);
    signed_in(&s, &headers, account.id, &hash, after_login(&f.next))
}

async fn logout(State(s): State<AppState>, headers: HeaderMap) -> Res {
    if let Some(token) = session_token(&headers) {
        auth::end_session(&s.db(), token)?;
    }
    Ok((
        [(header::SET_COOKIE, auth::clear_cookie(over_https(&headers)))],
        Redirect::to("/login"),
    )
        .into_response())
}

async fn forgot_password_page(State(s): State<AppState>) -> Res {
    Ok(views::forgot_password(&prefs::load(&s.db(), None)?).into_response())
}

async fn setup_page(State(s): State<AppState>) -> Res {
    if !s.auth.setup_pending() {
        return redirect("/login");
    }
    let prefs = prefs::load(&s.db(), None)?;
    Ok(views::setup(&prefs, None, "").into_response())
}

#[derive(Deserialize)]
struct SetupForm {
    #[serde(default)]
    code: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    confirm: String,
}

/// Creates the first account, an admin, for whoever has the setup code from the log, and signs them in.
async fn setup(
    State(s): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(f): Form<SetupForm>,
) -> Res {
    if !s.auth.setup_pending() {
        return redirect("/login");
    }
    let refuse = |status: StatusCode, msg: &str| -> Res {
        let prefs = prefs::load(&s.db(), None)?;
        let name: String = f.username.trim().chars().take(auth::USERNAME_MAX).collect();
        Ok((status, views::setup(&prefs, Some(msg), &name)).into_response())
    };
    if let Err(wait) = s.auth.try_attempt(&[auth::address_key(client_ip(&s, peer, &headers))]) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, &format!("Too many attempts. Try again in {}.", auth::minutes(wait)));
    }
    if !s.auth.setup_code_ok(&f.code) {
        return refuse(StatusCode::FORBIDDEN, "That setup code is not right. FoodPal prints it in its log when it starts.");
    }
    let username = match auth::clean_username(&f.username) {
        Ok(u) => u,
        Err(m) => return refuse(StatusCode::BAD_REQUEST, m),
    };
    if let Err(m) = auth::check_new_password(&f.password, &f.confirm) {
        return refuse(StatusCode::BAD_REQUEST, m);
    }
    let hash = auth::hash_blocking(f.password.clone()).await.map_err(AppError::Internal)?;
    let id = auth::create_first_admin(&s.db(), username, &hash)?;
    s.auth.setup_done();
    match id {
        Some(id) => signed_in(&s, &headers, id, &hash, "/"),
        None => redirect("/login"), // someone else finished setup first
    }
}

#[derive(Deserialize)]
struct PasswordForm {
    #[serde(default)]
    current: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    confirm: String,
}

/// Your own new password. Needs the current one (5 wrong tries per 15 minutes). Ends every session, this one included,
/// and starts a new one here: a copy of the old cookie stops working too.
async fn change_password(
    State(s): State<AppState>,
    Extension(me): Extension<Account>,
    headers: HeaderMap,
    sh: Shell,
    Form(f): Form<PasswordForm>,
) -> Res {
    let fail = |msg: &str| settings_error(&s, &me, &sh, views::Section::Account, msg, "");
    let key = auth::password_change_key(me.id);
    if let Err(wait) = s.auth.try_attempt(std::slice::from_ref(&key)) {
        return fail(&format!("Too many attempts. Try again in {}.", auth::minutes(wait)));
    }
    let old = auth::password_hash(&s.db(), me.id)?;
    if f.current.chars().count() > auth::PASSWORD_MAX {
        return fail("Your current password is not right.");
    }
    match auth::verify_blocking(f.current.clone(), old.clone()).await {
        Err(busy) => return fail(&busy.to_string()),
        Ok(false) => return fail("Your current password is not right."),
        Ok(true) => {}
    }
    s.auth.forget(&key.0);
    if let Err(m) = auth::check_new_password(&f.password, &f.confirm) {
        return fail(m);
    }
    let hash = auth::hash_blocking(f.password.clone()).await.map_err(AppError::Internal)?;
    let changed = auth::set_password(&s.db(), me.id, &hash, old.as_deref())?;
    if !changed {
        return fail("Your password was just changed somewhere else. Sign in again with the new one.");
    }
    signed_in(&s, &headers, me.id, &hash, "/settings?ok=password#account")
}

#[derive(Deserialize)]
struct PersonForm {
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    /// "1" when the box is ticked.
    #[serde(default)]
    admin: String,
}

async fn add_person(
    State(s): State<AppState>,
    Extension(me): Extension<Account>,
    headers: HeaderMap,
    sh: Shell,
    Form(f): Form<PersonForm>,
) -> Res {
    admin_only(&me)?;
    let draft: String = f.username.trim().chars().take(auth::USERNAME_MAX).collect();
    let fail = |msg: &str| settings_error(&s, &me, &sh, views::Section::People, msg, &draft);
    let username = match auth::clean_username(&f.username) {
        Ok(u) => u,
        Err(m) => return fail(m),
    };
    if let Err(m) = auth::check_new_password(&f.password, &f.password) {
        return fail(m);
    }
    let hash = auth::hash_blocking(f.password.clone()).await.map_err(AppError::Internal)?;
    let created = {
        let db = s.db(); // the lock must be gone before `fail` renders
        still_admin(&db, &headers)?;
        auth::create_account(&db, username, &hash, f.admin == "1")
    };
    match created {
        Ok(_) => redirect("/settings?ok=added#people"),
        Err(e) if db::is_constraint(&e) => fail("That username is taken."),
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
struct NewPasswordForm {
    #[serde(default)]
    password: String,
}

/// An admin sets someone else's password (they forgot theirs). Signs them out everywhere.
async fn reset_person_password(
    State(s): State<AppState>,
    Extension(me): Extension<Account>,
    headers: HeaderMap,
    sh: Shell,
    Path(id): Path<i64>,
    Form(f): Form<NewPasswordForm>,
) -> Res {
    admin_only(&me)?;
    if id == me.id {
        return Err(AppError::BadRequest("Change your own password under Account.".into()));
    }
    if let Err(m) = auth::check_new_password(&f.password, &f.password) {
        return settings_error(&s, &me, &sh, views::Section::People, m, "");
    }
    let hash = auth::hash_blocking(f.password.clone()).await.map_err(AppError::Internal)?;
    let changed = {
        let db = s.db();
        still_admin(&db, &headers)?;
        auth::set_password(&db, id, &hash, None)?
    };
    if !changed {
        return Err(AppError::NotFound);
    }
    redirect("/settings?ok=reset#people")
}

async fn remove_person(State(s): State<AppState>, Extension(me): Extension<Account>, Path(id): Path<i64>) -> Res {
    admin_only(&me)?;
    if id == me.id {
        return Err(AppError::BadRequest("You cannot remove yourself. Another admin can.".into()));
    }
    let removed = auth::delete_account(&s.db(), id)?;
    match removed {
        auth::Removed::Yes => redirect("/settings?ok=removed#people"),
        auth::Removed::NoSuchAccount => Err(AppError::NotFound),
        auth::Removed::LastAdmin => Err(AppError::BadRequest("FoodPal needs at least one admin.".into())),
    }
}

// ---------- lookups ----------

/// Name search in the bundled Ciqual food list: offline, instant, always 200 with a JSON array (empty for no match).
async fn lookup(Query(f): Query<Search>) -> Json<Vec<nutrition::Hit>> {
    Json(nutrition::search(&f.q))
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

    /// A new empty folder under the system temp folder, removed on drop. Tests never use the real home or working folder.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!("foodpal-test-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ingredient_names(path: &std::path::Path) -> Vec<String> {
        let c = Connection::open(path).unwrap();
        let mut stmt = c.prepare("SELECT name FROM ingredient ORDER BY name").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    #[test]
    fn database_path_decision() {
        use std::path::Path;
        let (home, cwd) = (Path::new("/home/ann"), Path::new("/srv/work"));
        let path = |db, xdg, home| db_path(db, xdg, home, cwd);
        // FOODPAL_DB is used exactly as given.
        assert_eq!(path(Some("my.db"), Some("/xdg"), Some(home)), Path::new("my.db"));
        assert_eq!(path(Some("/data/foodpal.db"), None, None), Path::new("/data/foodpal.db"));
        // Otherwise one fixed file per user, whatever the working folder is.
        assert_eq!(path(None, Some("/xdg"), Some(home)), Path::new("/xdg/foodpal/foodpal.db"));
        assert_eq!(path(None, None, Some(home)), Path::new("/home/ann/.local/share/foodpal/foodpal.db"));
        assert_eq!(db_path(None, None, Some(home), Path::new("/elsewhere")), path(None, None, Some(home)));
        // A relative XDG_DATA_HOME is ignored, as the XDG specification says.
        assert_eq!(path(None, Some("data"), Some(home)), Path::new("/home/ann/.local/share/foodpal/foodpal.db"));
        assert_eq!(path(None, Some("/xdg"), None), Path::new("/xdg/foodpal/foodpal.db"));
        // No home directory: the working folder, as before.
        assert_eq!(path(None, None, None), Path::new("/srv/work/foodpal.db"));
        assert_eq!(path(None, Some("data"), None), Path::new("/srv/work/foodpal.db"));
    }

    #[test]
    fn old_database_is_copied_once_and_never_changed() {
        let tmp = TempDir::new();
        let cwd = tmp.0.join("work");
        let target = tmp.0.join("share/foodpal/foodpal.db");
        std::fs::create_dir_all(&cwd).unwrap();
        let old = cwd.join("foodpal.db");

        // Nothing to copy: the folder is created, no database appears.
        assert_eq!(prepare_default_db(&target, &cwd).unwrap(), None);
        assert!(target.parent().unwrap().is_dir() && !target.exists());

        {
            let c = db::open(&old).unwrap();
            c.execute("INSERT INTO ingredient (name) VALUES ('Flour')", []).unwrap();
        }
        let old_bytes = std::fs::read(&old).unwrap();

        // Copied once, through a temporary name that is gone afterwards.
        assert_eq!(prepare_default_db(&target, &cwd).unwrap(), Some(old.clone()));
        assert_eq!(ingredient_names(&target), ["Flour"]);
        assert!(!target.with_extension("db.copying").exists());
        assert_eq!(std::fs::read(&old).unwrap(), old_bytes, "the old file is not modified");

        // The new file is the database from now on: it is never overwritten, even if the old file is still there.
        db::open(&target).unwrap().execute("INSERT INTO ingredient (name) VALUES ('Sugar')", []).unwrap();
        assert_eq!(prepare_default_db(&target, &cwd).unwrap(), None);
        assert_eq!(ingredient_names(&target), ["Flour", "Sugar"]);
        assert_eq!(std::fs::read(&old).unwrap(), old_bytes);

        // Without a home directory the default file is the old file itself: nothing to copy.
        assert_eq!(prepare_default_db(&old, &cwd).unwrap(), None);
        assert_eq!(std::fs::read(&old).unwrap(), old_bytes);
    }

    #[test]
    fn failed_copy_leaves_no_database_behind() {
        let tmp = TempDir::new();
        let cwd = tmp.0.join("work");
        let target = tmp.0.join("share/foodpal.db");
        std::fs::create_dir_all(&cwd).unwrap();
        let old = cwd.join("foodpal.db");
        std::fs::write(&old, b"this is not an SQLite database, just text, long enough to look like a file").unwrap();

        let err = prepare_default_db(&target, &cwd).unwrap_err().to_string();
        assert!(err.contains("could not copy"), "{err}");
        assert!(!target.exists() && !target.with_extension("db.copying").exists(), "no half-copied database");
        assert_eq!(std::fs::read(&old).unwrap(), b"this is not an SQLite database, just text, long enough to look like a file");
    }

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn line(ingredient_id: i64, quantity: f64, unit: &str) -> Line {
        Line { ingredient_id, quantity, unit: unit.into(), note: String::new() }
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
            ("step", "Chop\r\n\r\n Boil \r\n"),
        ]));
        let r = validate_recipe(&f).unwrap();
        assert_eq!((r.title.as_str(), r.servings), ("Soup", 2));
        assert_eq!(r.steps, ["Chop\n\n Boil"]);
        assert_eq!(
            r.items,
            [
                Line { ingredient_id: 3, quantity: 1.5, unit: "kg".into(), note: String::new() },
                Line { ingredient_id: 4, quantity: 2.0, unit: "pc".into(), note: String::new() },
            ]
        );
    }

    #[test]
    fn step_blocks_keep_their_order_and_lines() {
        let f = parse_recipe_form(pairs(&[
            ("title", "T"),
            ("servings", "2"),
            ("step", "  First line \r\nsecond line\r\n"),
            ("step", " \r\n "),
            ("step", "Third"),
            ("step", ""),
            ("step", "Fourth\t\n  indented"),
        ]));
        assert_eq!(f.steps.len(), 5, "the form keeps every block as posted");
        let r = validate_recipe(&f).unwrap();
        assert_eq!(r.steps, ["First line\nsecond line", "Third", "Fourth\n  indented"]);
        assert!(validate_recipe(&parse_recipe_form(pairs(&[("title", "T"), ("servings", "1")]))).unwrap().steps.is_empty());
    }

    #[test]
    fn step_limits() {
        let posted = |steps: Vec<String>| {
            let mut v = pairs(&[("title", "T"), ("servings", "1")]);
            v.extend(steps.into_iter().map(|s| ("step".to_string(), s)));
            validate_recipe(&parse_recipe_form(v))
        };
        let blocks = |n: usize| (0..n).map(|i| format!("Step {i}")).collect::<Vec<_>>();
        assert_eq!(posted(blocks(STEPS_MAX)).unwrap().steps.len(), STEPS_MAX);
        assert_eq!(posted(blocks(STEPS_MAX + 1)).unwrap_err(), "A recipe has at most 100 steps.");
        // Empty blocks do not count towards the limit.
        let mut with_blanks = blocks(STEPS_MAX);
        with_blanks.extend(vec![String::new(); 20]);
        assert_eq!(posted(with_blanks).unwrap().steps.len(), STEPS_MAX);

        assert!(posted(vec!["x".repeat(STEP_MAX)]).is_ok());
        let err = posted(vec!["ok".into(), "x".repeat(STEP_MAX + 1)]).unwrap_err();
        assert_eq!(err, "Step 2 has more than 5000 characters. Split it into two steps.");
        // Characters, not bytes; and the line breaks and trailing spaces that get dropped do not count.
        assert!(posted(vec!["é".repeat(STEP_MAX)]).is_ok());
        assert!(posted(vec![format!("{}\r\n   ", "x".repeat(STEP_MAX))]).is_ok());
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
                grams_per_piece: None,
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
            let items = ids.iter().map(|id| line(*id, 100.0, "g")).collect();
            db::save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    servings: 2,
                    items,
                    ..Default::default()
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
            grams_per_piece: None,
        };
        let milk_id = db::save_ingredient(&c, None, &milk).unwrap();
        let (breakfast, dinners) = (
            db::create_folder(&c, "Breakfast").unwrap(),
            db::create_folder(&c, "Dinners").unwrap(),
        );
        let mk = |title: &str, folder_id: Option<i64>, with_milk: bool| {
            let items = if with_milk {
                vec![line(milk_id, 100.0, "g")]
            } else {
                vec![]
            };
            db::save_recipe(
                &c,
                None,
                &RecipeInput {
                    title: title.into(),
                    servings: 1,
                    folder_id,
                    items,
                    ..Default::default()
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

    fn ok_recipe(extra: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut fields = vec![("title", "T"), ("servings", "2")];
        fields.extend_from_slice(extra);
        pairs(&fields)
    }

    #[test]
    fn source_url_validation() {
        for ok in [
            "https://example.com",
            "http://example.com/a/b?c=d#e",
            "HTTPS://Example.COM/Path",
            "https://sub.example.co.uk:8080/x",
            "https://user:pw@example.com/",
            "http://localhost:3000",
            "https://[::1]:8080/x",
            "http://192.168.0.1/recipe",
            "https://caf\u{e9}.example/",
        ] {
            assert_eq!(validate_source_url(ok), Ok(ok.to_string()), "{ok}");
        }
        assert_eq!(validate_source_url("  https://example.com/x  "), Ok("https://example.com/x".to_string()));
        assert_eq!(validate_source_url(""), Ok(String::new()));
        assert_eq!(validate_source_url("   "), Ok(String::new()));
        for bad in [
            "example.com",
            "www.example.com/recipe",
            "javascript:alert(1)",
            "JavaScript://example.com/%0aalert(1)",
            "data:text/html,<script>alert(1)</script>",
            "ftp://example.com/file",
            "file:///etc/passwd",
            "//example.com/x",
            "/relative/path",
            "https://",
            "http:///path",
            "https://@/",
            "https:// example.com",
            "https://exa mple.com",
            "https://example.com/\nx",
            "https://exa<mple>.com",
            "mailto:me@example.com",
            "httpx://example.com",
        ] {
            assert!(validate_source_url(bad).is_err(), "{bad:?}");
        }
        let long = format!("https://example.com/{}", "a".repeat(SOURCE_URL_MAX));
        assert!(validate_source_url(&long).is_err());
        let exactly = format!("https://example.com/{}", "a".repeat(SOURCE_URL_MAX - "https://example.com/".len()));
        assert!(validate_source_url(&exactly).is_ok());
        // Through the form: a bad address rejects the recipe, a good one is stored.
        let f = parse_recipe_form(ok_recipe(&[("source_url", "javascript:alert(1)")]));
        assert!(validate_recipe(&f).unwrap_err().contains("http"));
        let f = parse_recipe_form(ok_recipe(&[("source_url", " https://example.com/r ")]));
        assert_eq!(validate_recipe(&f).unwrap().source_url, "https://example.com/r");
    }

    #[test]
    fn minutes_validation() {
        assert_eq!(validate_minutes("", "Prep time"), Ok(None));
        assert_eq!(validate_minutes("  ", "Prep time"), Ok(None));
        assert_eq!(validate_minutes("0", "Prep time"), Ok(Some(0)));
        assert_eq!(validate_minutes(" 45 ", "Prep time"), Ok(Some(45)));
        assert_eq!(validate_minutes("1440", "Prep time"), Ok(Some(1440)));
        for bad in ["1441", "-1", "1.5", "x", "1e2", "NaN", "99999999999999999999", "+-3"] {
            let e = validate_minutes(bad, "Cook time").unwrap_err();
            assert!(e.starts_with("Cook time"), "{bad}: {e}");
        }
        let f = parse_recipe_form(ok_recipe(&[("prep_minutes", "15"), ("cook_minutes", "")]));
        let r = validate_recipe(&f).unwrap();
        assert_eq!((r.prep_minutes, r.cook_minutes), (Some(15), None));
        assert!(validate_recipe(&parse_recipe_form(ok_recipe(&[("cook_minutes", "2000")]))).is_err());
    }

    #[test]
    fn description_and_note_validation() {
        assert_eq!(validate_description("  Soup.\r\n\r\nWarm. \r"), Ok("Soup.\n\nWarm.".to_string()));
        assert_eq!(validate_description(""), Ok(String::new()));
        let exactly = "\u{e9}".repeat(DESCRIPTION_MAX);
        assert_eq!(validate_description(&exactly), Ok(exactly));
        assert!(validate_description(&"a".repeat(DESCRIPTION_MAX + 1)).is_err());
        assert!(validate_description("a\0b").is_err());
        assert!(validate_description("a\u{7}b").is_err());

        assert_eq!(validate_note("  chopped "), Ok("chopped".to_string()));
        assert_eq!(validate_note(""), Ok(String::new()));
        assert!(validate_note(&"a".repeat(NOTE_MAX)).is_ok());
        assert!(validate_note(&"a".repeat(NOTE_MAX + 1)).is_err());
        assert!(validate_note("two\nlines").is_err());
        assert!(validate_note("tab\there").is_err());

        // Notes ride along per row, in order, and a form without notes still has its rows.
        let f = parse_recipe_form(pairs(&[
            ("title", "T"), ("servings", "1"),
            ("ingredient_id", "1"), ("quantity", "1"), ("unit", "g"), ("note", "diced"),
            ("ingredient_id", "2"), ("quantity", "2"), ("unit", "pc"), ("note", ""),
        ]));
        let r = validate_recipe(&f).unwrap();
        assert_eq!(r.items[0].note, "diced");
        assert_eq!(r.items[1].note, "");
        let old = parse_recipe_form(pairs(&[
            ("title", "T"), ("servings", "1"), ("ingredient_id", "1"), ("quantity", "1"), ("unit", "g"),
        ]));
        assert_eq!(validate_recipe(&old).unwrap().items.len(), 1);
        let too_long = "n".repeat(NOTE_MAX + 1);
        let f = parse_recipe_form(pairs(&[
            ("title", "T"), ("servings", "1"),
            ("ingredient_id", "1"), ("quantity", "1"), ("unit", "g"), ("note", &too_long),
        ]));
        assert!(validate_recipe(&f).is_err());
        let f = parse_recipe_form(ok_recipe(&[("description", &"d".repeat(DESCRIPTION_MAX + 1))]));
        assert!(validate_recipe(&f).is_err());
    }

    #[test]
    fn photos_are_recognised_by_their_first_bytes_only() {
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D];
        let webp = *b"RIFF\x24\0\0\0WEBPVP8 ";
        assert_eq!(sniff_image(&jpeg), Some("image/jpeg"));
        assert_eq!(sniff_image(&png), Some("image/png"));
        assert_eq!(sniff_image(&webp), Some("image/webp"));
        // Not images we take: GIF, SVG (also when it pretends to be a PNG), BMP, HTML, other RIFF files, nothing.
        for (what, bytes) in [
            ("gif", &b"GIF89a\x01\0\x01\0"[..]),
            ("svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"),
            ("svg with xml header", b"<?xml version=\"1.0\"?><svg/>"),
            ("bmp", b"BM\x36\0\0\0\0\0"),
            ("html", b"<!DOCTYPE html><script>alert(1)</script>"),
            ("wav", b"RIFF\x24\0\0\0WAVEfmt "),
            ("riff too short", b"RIFF\x24\0\0\0WEB"),
            ("truncated jpeg", &[0xFF, 0xD8]),
            ("truncated png", &[0x89, b'P', b'N']),
            ("empty", b""),
        ] {
            assert_eq!(sniff_image(bytes), None, "{what}");
        }
        // The same bytes are judged the same whatever name or type the browser sends: only the content counts.
        assert!(check_photo(&jpeg).is_ok());
        let Refused(status, message) = check_photo(b"<svg/>").unwrap_err();
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("JPEG, PNG or WebP"), "{message}");
        assert_eq!(check_photo(b"").unwrap_err().0, StatusCode::BAD_REQUEST);
        let mut big = png.to_vec();
        big.resize(PHOTO_MAX + 1, 0);
        assert_eq!(check_photo(&big).unwrap_err().0, StatusCode::PAYLOAD_TOO_LARGE);
        big.truncate(PHOTO_MAX);
        assert!(check_photo(&big).is_ok(), "exactly 5 MB is fine");
        assert_eq!(PhotoPage::from_field("edit"), PhotoPage::Edit);
        assert_eq!(PhotoPage::from_field("anything else"), PhotoPage::View);
        assert_eq!(PhotoPage::Edit.path(4), "/recipes/4/edit");
        assert_eq!(PhotoPage::View.path(4), "/recipes/4");
    }

    #[test]
    fn shopping_name_validation() {
        assert_eq!(validate_shopping_name("  Paper towels "), Ok("Paper towels".to_string()));
        assert_eq!(validate_shopping_name("Cr\u{e8}me fra\u{ee}che \u{1f9c8}").unwrap(), "Cr\u{e8}me fra\u{ee}che \u{1f9c8}");
        let exactly = "a".repeat(SHOPPING_NAME_MAX);
        assert_eq!(validate_shopping_name(&exactly), Ok(exactly));
        assert!(validate_shopping_name(&"\u{e9}".repeat(SHOPPING_NAME_MAX)).is_ok(), "characters, not bytes");
        for bad in ["", "   ", "\t\n", &"a".repeat(SHOPPING_NAME_MAX + 1), "a\nb", "a\0b"] {
            assert!(validate_shopping_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn piece_weight_validation() {
        assert_eq!(validate_piece_weight(""), Ok(None));
        assert_eq!(validate_piece_weight(" "), Ok(None));
        assert_eq!(validate_piece_weight("50"), Ok(Some(50.0)));
        assert_eq!(validate_piece_weight(" 0.5 "), Ok(Some(0.5)));
        assert_eq!(validate_piece_weight("10000"), Ok(Some(10000.0)));
        for bad in ["0", "-5", "10000.01", "1e9", "NaN", "inf", "abc", "5 g"] {
            assert!(validate_piece_weight(bad).is_err(), "{bad}");
        }
        let mut f = IngredientForm { name: "Egg".into(), ..IngredientForm::blank() };
        assert_eq!(validate_ingredient(&f).unwrap().grams_per_piece, None);
        f.grams_per_piece = "50".into();
        assert_eq!(validate_ingredient(&f).unwrap().grams_per_piece, Some(50.0));
        f.grams_per_piece = "0".into();
        assert!(validate_ingredient(&f).is_err());
        let parsed = parse_ingredient_form(pairs(&[("name", "Egg"), ("kcal", "143"), ("protein", "13"), ("fat", "10"), ("carbs", "1"), ("grams_per_piece", "55")]));
        assert_eq!(validate_ingredient(&parsed).unwrap().grams_per_piece, Some(55.0));
    }

    #[test]
    fn recipe_search_by_ingredient_name_through_the_list() {
        let c = Connection::open_in_memory().unwrap();
        db::init(&c).unwrap();
        let ing = |name: &str| {
            db::save_ingredient(&c, None, &Ingredient {
                id: 0, name: name.into(), kcal: 100.0, protein: 0.0, fat: 0.0, carbs: 0.0, allergens: vec![], grams_per_piece: Some(50.0),
            }).unwrap()
        };
        let (egg, rice) = (ing("Eggs"), ing("Rice"));
        let mk = |title: &str, items: Vec<Line>| {
            db::save_recipe(&c, None, &RecipeInput { title: title.into(), servings: 2, items, ..Default::default() }).unwrap()
        };
        mk("Fried rice", vec![line(rice, 200.0, "g"), line(egg, 2.0, "pc")]);
        mk("Boiled", vec![line(egg, 4.0, "pc")]);
        mk("Plain", vec![line(rice, 100.0, "g")]);
        let titles = |q: &str| -> Vec<String> {
            recipe_cards(&c, q, Scope::All, &[]).unwrap().into_iter().map(|x| x.recipe.title).collect()
        };
        assert_eq!(titles("eggs"), ["Boiled", "Fried rice"]);
        assert_eq!(titles("EGG"), ["Boiled", "Fried rice"]);
        assert_eq!(titles("rice"), ["Fried rice", "Plain"]); // title and ingredient both match: listed once
        assert!(titles("flour").is_empty());
        // Pieces count through the piece weight: 4 eggs x 50 g = 200 g = 200 kcal, so 100 kcal for each of 2 servings.
        let cards = recipe_cards(&c, "boiled", Scope::All, &[]).unwrap();
        assert_eq!(cards[0].kcal, 100.0);
    }

    #[test]
    fn sign_in_redirect_target_is_a_local_path() {
        assert_eq!(after_login("/recipes/3?servings=2"), "/recipes/3?servings=2");
        assert_eq!(after_login("/shopping#add"), "/shopping#add");
        assert_eq!(after_login("/"), "/");
        for evil in [
            "", "https://evil.example/", "//evil.example", "/\\evil.example", "\\\\evil.example", "http:evil.example",
            "javascript:alert(1)", "evil.example", "/ok\nSet-Cookie: x=y", "/a\rb", "/\u{7}",
        ] {
            assert_eq!(after_login(evil), "/", "{evil:?}");
        }
        // What the gate puts into ?next= survives the round trip through the query string.
        let target = "/recipes/3?servings=2&added=1";
        let enc = views::urlenc(target);
        assert!(!enc.contains('/') && !enc.contains('?') && !enc.contains('&'));
        assert_eq!(after_login(target), target);
    }

    #[test]
    fn proxy_and_cookie_headers() {
        let mut h = HeaderMap::new();
        assert!(!over_https(&h));
        assert_eq!(session_token(&h), None);
        h.insert("x-forwarded-proto", "https".parse().unwrap());
        assert!(over_https(&h));
        h.insert("x-forwarded-proto", "http".parse().unwrap());
        assert!(!over_https(&h));
        h.insert(header::COOKIE, "a=b; foodpal_session=tok123".parse().unwrap());
        assert_eq!(session_token(&h), Some("tok123"));
    }

    #[test]
    fn servings_from_forms() {
        assert_eq!(parse_servings(Some(" 6 ")), Some(6));
        assert_eq!(parse_servings(Some("1000")), Some(1000));
        for bad in [None, Some(""), Some("0"), Some("-2"), Some("x"), Some("1.5"), Some("1001"), Some("9223372036854775807")] {
            assert_eq!(parse_servings(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn unsafe_characters_are_refused() {
        assert!(!has_unsafe_char("Cr\u{e8}me br\u{fb}l\u{e9}e \u{1f36e}", &[]));
        assert!(!has_unsafe_char("line\nline", &['\n']));
        for bad in ["a\0b", "a\nb", "a\x1b[31m", "a\u{7f}", "gnp.\u{202e}exe", "a\u{2066}b"] {
            assert!(has_unsafe_char(bad, &[]), "{bad:?}");
        }
        assert!(validate_folder_name("Soups\u{202e}").is_err());
        assert!(validate_shopping_name("milk\0").is_err());
        assert!(validate_steps(&["Stir\u{1b}".into()]).is_err());
        assert_eq!(validate_steps(&["Stir\tgently".into()]).unwrap(), ["Stir gently"], "tabs from pasted text become spaces");
    }

    #[test]
    fn huge_recipe_forms_are_cut_short_and_refused() {
        let mut fields = vec![("title".to_string(), "Soup".to_string()), ("servings".to_string(), "2".to_string())];
        for _ in 0..10_000 {
            fields.push(("ingredient_id".into(), "1".into()));
            fields.push(("quantity".into(), "1".into()));
            fields.push(("unit".into(), "g".into()));
            fields.push(("step".into(), "Stir.".into()));
        }
        let f = parse_recipe_form(fields);
        assert!(f.rows.len() <= ROWS_MAX + 11 && f.steps.len() <= 2 * STEPS_MAX + 1, "{} rows", f.rows.len());
        assert!(validate_recipe(&f).unwrap_err().contains("at most"));
        let mut long = RecipeForm { title: "x".repeat(NAME_MAX + 1), servings: "1".into(), ..Default::default() };
        assert!(validate_recipe(&long).unwrap_err().contains("at most 200"));
        long.title = "Tab\there".into();
        assert!(validate_recipe(&long).is_err());
        long.title = "\u{e9}".repeat(NAME_MAX);
        assert!(validate_recipe(&long).is_ok(), "characters are counted, not bytes");
    }

    #[test]
    fn forwarded_entries_come_last_first_across_lines() {
        let mut h = HeaderMap::new();
        assert_eq!(forwarded_for(&h).count(), 0);
        h.append("x-forwarded-for", header::HeaderValue::from_bytes(b"\xff\xfe, 203.0.113.7").unwrap());
        h.append("x-forwarded-for", header::HeaderValue::from_static("198.51.100.2"));
        let got: Vec<&[u8]> = forwarded_for(&h).collect();
        assert_eq!(got, [b"198.51.100.2".as_slice(), b" 203.0.113.7", b"\xff\xfe"]);
    }

    #[test]
    fn cross_site_changes_are_refused() {
        let h = |pairs: &[(&'static str, &str)]| {
            let mut m = HeaderMap::new();
            for (k, v) in pairs {
                m.insert(*k, v.parse().unwrap());
            }
            m
        };
        let host = ("host", "food.local:8080");
        assert!(same_origin(&Method::GET, &h(&[("sec-fetch-site", "cross-site")])), "reading is fine");
        assert!(same_origin(&Method::POST, &h(&[("sec-fetch-site", "same-origin")])));
        assert!(!same_origin(&Method::POST, &h(&[("sec-fetch-site", "cross-site")])));
        assert!(!same_origin(&Method::POST, &h(&[("sec-fetch-site", "same-site")])), "a sibling subdomain is another site");
        assert!(same_origin(&Method::POST, &h(&[host, ("origin", "http://food.local:8080")])));
        assert!(same_origin(&Method::POST, &h(&[host, ("origin", "https://FOOD.local:8080")])));
        assert!(!same_origin(&Method::POST, &h(&[host, ("origin", "http://evil.example")])));
        assert!(!same_origin(&Method::POST, &h(&[host, ("origin", "null")])));
        assert!(!same_origin(&Method::POST, &h(&[host, ("origin", "http://food.local:8080.evil.example")])));
        assert!(same_origin(&Method::POST, &h(&[host, ("x-forwarded-host", "food.example.org"), ("origin", "https://food.example.org")])));
        assert!(same_origin(&Method::POST, &h(&[host])), "no browser headers: not a browser page");
    }

    /// The whole app on a free local port with a new database: its address and setup code.
    async fn start_app(tmp: &TempDir) -> (String, String) {
        let conn = db::open(&tmp.0.join("t.db")).unwrap();
        let state = AppState {
            auth: Arc::new(auth::Auth::new(auth::account_count(&conn).unwrap() == 0).unwrap()),
            db: Arc::new(Mutex::new(conn)),
            http: nutrition::client().unwrap(),
            proxies: Arc::new(auth::TrustedProxies::default()),
        };
        let code = state.auth.setup_code().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, app(state).into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
        });
        (base, code)
    }

    struct Client {
        base: String,
        http: reqwest::Client,
    }

    impl Client {
        async fn get(&self, path: &str, cookie: &str) -> reqwest::Response {
            self.http.get(format!("{}{path}", self.base)).header("cookie", cookie).send().await.unwrap()
        }

        async fn post(&self, path: &str, cookie: &str, form: &[(&str, &str)]) -> reqwest::Response {
            self.http.post(format!("{}{path}", self.base)).header("cookie", cookie).header("content-type", FORM).body(form_body(form)).send().await.unwrap()
        }
    }

    const FORM: &str = "application/x-www-form-urlencoded";

    fn form_body(form: &[(&str, &str)]) -> String {
        form.iter().map(|(k, v)| format!("{}={}", views::urlenc(k), views::urlenc(v))).collect::<Vec<_>>().join("&")
    }

    fn location(r: &reqwest::Response) -> &str {
        r.headers().get("location").map_or("", |v| v.to_str().unwrap())
    }

    /// "foodpal_session=<token>" from a sign-in answer.
    fn session(r: &reqwest::Response) -> String {
        let set = r.headers().get("set-cookie").expect("a session cookie").to_str().unwrap();
        set.split(';').next().unwrap().to_string()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn accounts_end_to_end() {
        let tmp = TempDir::new();
        let (base, code) = start_app(&tmp).await;
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
        let c = Client { base, http };

        // Before setup everything leads to the setup page, and every answer carries the strict headers.
        let r = c.get("/", "").await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/setup"));
        assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("script-src 'self'"));
        assert_eq!(r.headers()["x-frame-options"], "DENY");
        assert_eq!(c.get("/login", "").await.status(), 303);
        assert_eq!(c.get("/forgot-password", "").await.status(), 303);
        assert_eq!(c.get("/api/ingredients?q=a", "").await.status(), 401);
        assert_eq!(c.get("/setup", "").await.status(), 200);
        let admin = [("code", code.as_str()), ("username", "ann"), ("password", "correct horse"), ("confirm", "correct horse")];
        let mut wrong = admin;
        wrong[0].1 = "AAAA-AAAA-AAAA";
        assert_eq!(c.post("/setup", "", &wrong).await.status(), 403);
        let mut short = admin;
        (short[2].1, short[3].1) = ("short", "short");
        assert_eq!(c.post("/setup", "", &short).await.status(), 400);
        let r = c.post("/setup", "", &admin).await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/"));
        let ann = session(&r);
        assert!(r.headers()["set-cookie"].to_str().unwrap().contains("HttpOnly; SameSite=Lax"));

        // Setup is over; pages now need a session.
        assert_eq!(location(&c.post("/setup", "", &admin).await), "/login");
        let r = c.get("/?folder=1", "").await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/login?next=%2F%3Ffolder%3D1"));
        assert_eq!(c.get("/", "foodpal_session=00").await.status(), 303);
        assert_eq!(c.get("/forgot-password", "").await.status(), 200, "open without an account");
        let page = c.get("/", &ann).await;
        assert_eq!(page.status(), 200);
        assert!(page.text().await.unwrap().contains(">ann<"), "the sidebar names who is signed in");

        // Odd input gets an answer, never a server error: very long searches, non-ASCII return paths.
        let long = "a".repeat(49_999);
        assert_eq!(c.get(&format!("/?q={long}"), &ann).await.status(), 200);
        assert_eq!(c.get(&format!("/ingredients?q={}", "_".repeat(25_000)), &ann).await.status(), 200, "escaping doubles each _");
        assert_eq!(c.get(&format!("/api/ingredients?q={long}"), &ann).await.status(), 200);
        assert_eq!(c.get(&format!("/api/lookup?q={}", "a+".repeat(24_000)), &ann).await.status(), 200);
        let r = c.get("/login?next=/%C3%A9", &ann).await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/"));
        let r = c.post("/settings/appearance", &ann, &[("theme", "dark"), ("back", "/\u{e9}")]).await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/settings"));

        // Error pages for signed-out visitors show no data (folder names are data).
        assert_eq!(c.post("/folders", &ann, &[("name", "Secret stash")]).await.status(), 303);
        assert!(c.get("/", &ann).await.text().await.unwrap().contains("Secret stash"));
        let missing = c.get("/assets/nope", "").await;
        assert_eq!(missing.status(), 404);
        assert!(!missing.text().await.unwrap().contains("Secret stash"));
        let odd = c.http.post(format!("{}/login", c.base)).header("content-type", "text/plain").body("x").send().await.unwrap();
        assert!(odd.status().is_client_error());
        assert!(!odd.text().await.unwrap().contains("Secret stash"));

        // The admin adds Bob, who signs in but cannot manage people or download backups.
        let r = c.post("/settings/people", &ann, &[("username", "bob"), ("password", "bob's password")]).await;
        assert_eq!(location(&r), "/settings?ok=added#people");
        assert_eq!(c.post("/settings/people", &ann, &[("username", "BOB"), ("password", "12345678")]).await.status(), 400, "taken");
        assert_eq!(c.post("/settings/people", &ann, &[("username", "x y"), ("password", "12345678")]).await.status(), 400);
        assert_eq!(c.post("/login", "", &[("username", "bob"), ("password", "wrong password")]).await.status(), 403);
        assert_eq!(c.post("/login", "", &[("username", "nobody"), ("password", "wrong password")]).await.status(), 403);
        let r = c.post("/login", "", &[("username", "Bob"), ("password", "bob's password"), ("next", "/shopping")]).await;
        assert_eq!((r.status().as_u16(), location(&r)), (303, "/shopping"));
        let bob = session(&r);
        assert_ne!(bob, ann);
        assert_eq!(c.get("/settings/backup", &bob).await.status(), 403);
        assert_eq!(c.post("/settings/people", &bob, &[("username", "eve"), ("password", "12345678"), ("admin", "1")]).await.status(), 403);
        assert_eq!(c.post("/settings/people/1/delete", &bob, &[]).await.status(), 403);
        assert_eq!(c.post("/settings/people/1/password", &bob, &[("password", "taken over")]).await.status(), 403);
        let settings = c.get("/settings", &bob).await.text().await.unwrap();
        assert!(!settings.contains("Add a person") && !settings.contains("Download backup"));
        assert_eq!(c.get("/settings/backup", &ann).await.status(), 200);

        // Cross-site forms are refused even with a valid session.
        let forged = c.http.post(format!("{}/folders", c.base)).header("cookie", &ann).header("sec-fetch-site", "cross-site").header("content-type", FORM).body("name=x").send().await.unwrap();
        assert_eq!(forged.status(), 403);
        let forged = c.http.post(format!("{}/folders", c.base)).header("cookie", &ann).header("origin", "http://evil.example").header("content-type", FORM).body("name=x").send().await.unwrap();
        assert_eq!(forged.status(), 403);

        // Bob changes his password: every old session ends, this browser gets a new one.
        let other = session(&c.post("/login", "", &[("username", "bob"), ("password", "bob's password")]).await);
        let r = c.post("/settings/password", &bob, &[("current", "wrong"), ("password", "new password"), ("confirm", "new password")]).await;
        assert_eq!(r.status(), 400);
        let r = c.post("/settings/password", &bob, &[("current", "bob's password"), ("password", "new password"), ("confirm", "new password")]).await;
        assert_eq!(location(&r), "/settings?ok=password#account");
        let old = bob;
        let bob = session(&r);
        assert_eq!(c.get("/", &bob).await.status(), 200);
        assert_eq!(c.get("/", &old).await.status(), 303, "a copy of the old cookie stops working");
        assert_eq!(c.get("/", &other).await.status(), 303);

        // Ann cannot remove herself; removing Bob signs him out.
        assert_eq!(c.post("/settings/people/1/delete", &ann, &[]).await.status(), 400);
        assert_eq!(location(&c.post("/settings/people/2/delete", &ann, &[]).await), "/settings?ok=removed#people");
        assert_eq!(c.get("/", &bob).await.status(), 303);

        // Signing out ends the session on the server, not only in the browser.
        assert_eq!(location(&c.post("/logout", &ann, &[]).await), "/login");
        assert_eq!(c.get("/", &ann).await.status(), 303);
    }
}
