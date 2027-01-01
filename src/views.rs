//! HTML pages (maud). Styles live in `assets/style.css`, behavior in `assets/app.js`
//! and the icon sprite in `assets/sprite.svg`; all three are embedded in the binary.

use crate::db::{ALLERGENS, Counts, Folder, Ingredient, Item, Recipe, Scope, ShopItem};
use crate::nutrition::{self, UNITS, fmt_qty};
use crate::shopping;
use crate::prefs::{self, Appearance};
use maud::{DOCTYPE, Html, html};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const CSS: &str = include_str!("assets/style.css");
pub const JS: &str = include_str!("assets/app.js");
// XSS-SAFETY: a static file of this repository, no user input.
const SPRITE: Html = Html::from_already_escaped_const(include_str!("assets/sprite.svg"));
const FAVICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'%3E%3Cpath d='M3 7.5A2.5 2.5 0 0 1 5.5 5h3.6a2 2 0 0 1 1.6.8L12 7.5h6.5A2.5 2.5 0 0 1 21 10v7.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5Z' fill='%23FFB07C'/%3E%3Ccircle cx='12' cy='14' r='3.4' fill='none' stroke='%231A1410' stroke-width='1.8'/%3E%3C/svg%3E";

// ---------- form state ----------

/// Raw recipe form fields, kept as strings so a rejected form can be shown again as typed.
#[derive(Default)]
pub struct RecipeForm {
    pub title: String,
    pub servings: String,
    /// The step blocks as typed, in order.
    pub steps: Vec<String>,
    /// A folder id, or empty for unfiled.
    pub folder_id: String,
    pub description: String,
    pub prep_minutes: String,
    pub cook_minutes: String,
    pub source_url: String,
    pub rows: Vec<RowForm>,
}

#[derive(Default)]
pub struct RowForm {
    pub ingredient_id: String,
    pub quantity: String,
    pub unit: String,
    pub note: String,
}

impl RecipeForm {
    /// An empty form; `folder` preselects a folder.
    pub fn blank(folder: Option<i64>) -> Self {
        RecipeForm {
            servings: "4".into(),
            folder_id: folder.map(|f| f.to_string()).unwrap_or_default(),
            rows: vec![RowForm::default()],
            ..Default::default()
        }
    }

    pub fn from_db(r: &Recipe, items: &[Item]) -> Self {
        RecipeForm {
            title: r.title.clone(),
            servings: r.servings.to_string(),
            steps: r.steps.clone(),
            folder_id: r.folder_id.map(|f| f.to_string()).unwrap_or_default(),
            description: r.description.clone(),
            prep_minutes: r.prep_minutes.map(|m| m.to_string()).unwrap_or_default(),
            cook_minutes: r.cook_minutes.map(|m| m.to_string()).unwrap_or_default(),
            source_url: r.source_url.clone(),
            rows: items
                .iter()
                .map(|i| RowForm {
                    ingredient_id: i.ingredient.id.to_string(),
                    quantity: i.quantity.to_string(),
                    unit: i.unit.clone(),
                    note: i.note.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Default)]
pub struct IngredientForm {
    pub name: String,
    pub kcal: String,
    pub protein: String,
    pub fat: String,
    pub carbs: String,
    pub allergens: Vec<&'static str>,
    /// Grams in one piece; empty for "not set".
    pub grams_per_piece: String,
}

impl IngredientForm {
    pub fn blank() -> Self {
        let zero = || "0".to_string();
        IngredientForm {
            kcal: zero(),
            protein: zero(),
            fat: zero(),
            carbs: zero(),
            ..Default::default()
        }
    }
}

impl From<&Ingredient> for IngredientForm {
    fn from(i: &Ingredient) -> Self {
        IngredientForm {
            name: i.name.clone(),
            kcal: i.kcal.to_string(),
            protein: i.protein.to_string(),
            fat: i.fat.to_string(),
            carbs: i.carbs.to_string(),
            allergens: i.allergens.clone(),
            grams_per_piece: i.grams_per_piece.map(|g| g.to_string()).unwrap_or_default(),
        }
    }
}

/// Recipe list state: which recipes to show and how. Round-trips through the query string.
#[derive(Clone, Debug, Default)]
pub struct ListQuery {
    pub scope: Scope,
    pub q: String,
    pub free_of: Vec<&'static str>,
    pub view: Option<&'static str>,
}

/// Percent-encodes everything but unreserved characters.
pub fn urlenc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl ListQuery {
    pub fn href(&self) -> String {
        let mut p: Vec<String> = Vec::new();
        match self.scope {
            Scope::All => {}
            Scope::Favorites => p.push("fav=1".into()),
            Scope::Unfiled => p.push("folder=unfiled".into()),
            Scope::Folder(id) => p.push(format!("folder={id}")),
        }
        if !self.q.is_empty() {
            p.push(format!("q={}", urlenc(&self.q)));
        }
        p.extend(self.free_of.iter().map(|a| format!("free_of={a}")));
        if let Some(v) = self.view {
            p.push(format!("view={v}"));
        }
        if p.is_empty() {
            "/".into()
        } else {
            format!("/?{}", p.join("&"))
        }
    }

    fn with(&self, f: impl FnOnce(&mut ListQuery)) -> ListQuery {
        let mut c = self.clone();
        f(&mut c);
        c
    }
}

/// A recipe with what the list needs to show: kcal per serving and its allergens.
pub struct Card {
    pub recipe: Recipe,
    pub kcal: f64,
    pub allergens: Vec<&'static str>,
}

/// What every page needs for the app shell: appearance, the sidebar's folders and counts, and where
/// the theme toggle should return to.
pub struct Shell {
    pub prefs: Appearance,
    pub folders: Vec<Folder>,
    pub counts: Counts,
    pub back: String,
    /// Who is signed in (None only on error pages that could not tell).
    pub user: Option<crate::auth::Account>,
}

impl Shell {
    pub fn plain() -> Shell {
        Shell {
            prefs: Appearance::default(),
            folders: Vec::new(),
            counts: Counts::default(),
            back: "/".into(),
            user: None,
        }
    }

    fn folder(&self, id: i64) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
}

// ---------- small building blocks ----------

fn icon_c(name: &str, class: &str) -> Html {
    // XSS-SAFETY: callers pass hardcoded icon names and classes, never user input.
    Html::from_already_escaped(format!(
        r##"<svg class="i {class}" aria-hidden="true" focusable="false"><use href="#i-{name}"/></svg>"##
    ))
}

fn icon(name: &str) -> Html {
    icon_c(name, "")
}

fn art(name: &str) -> Html {
    // XSS-SAFETY: hardcoded names only.
    Html::from_already_escaped(format!(
        r##"<svg class="art" viewBox="0 0 160 120" aria-hidden="true" focusable="false"><use href="#art-{name}"/></svg>"##
    ))
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "<b>3</b> recipes" with the number in the monospace face.
fn counted(n: i64, one: &str, many: &str) -> Html {
    html! { span.num { (n) } " " (if n == 1 { one } else { many }) }
}

fn servings_label(n: i64) -> &'static str {
    if n == 1 { "serving" } else { "servings" }
}

/// Labels of the given allergen keys, in `ALLERGENS` order.
fn labels(keys: &[&str]) -> Vec<&'static str> {
    ALLERGENS
        .iter()
        .filter(|(k, _)| keys.contains(k))
        .map(|(_, l)| *l)
        .collect()
}

/// Allergen pills; with `max` only that many are shown and the rest collapse into "+N".
fn chips(keys: &[&str], max: Option<usize>) -> Html {
    let all = labels(keys);
    let shown = max.map_or(all.len(), |m| m.min(all.len()));
    let rest = &all[shown..];
    html! {
        @if !all.is_empty() {
            span.chips {
                span.sr { "Allergens: " }
                @for l in &all[..shown] { span.chip { (l) } }
                @if !rest.is_empty() { span.chip.more title=(rest.join(", ")) { "+" (rest.len()) span.sr { " more: " (rest.join(", ")) } } }
            }
        }
    }
}

/// One toggle chip per allergen, all named `name`; `selected` are ticked. The checkbox stays real and focusable.
fn allergen_toggles(name: &str, selected: &[&str]) -> Html {
    html! {
        div.tchips {
            @for (key, label) in ALLERGENS {
                label.tchip { input type="checkbox" name=(name) value=(key) checked[selected.contains(&key)]; span { (label) } }
            }
        }
    }
}

fn notice(kind: &str, msg: &str) -> Html {
    let ic = match kind {
        "error" => "alert",
        "success" => "circle-check",
        _ => "info",
    };
    html! {
        div class={"notice " (kind)} role=(if kind == "error" { "alert" } else { "status" }) { (icon(ic)) span { (msg) } }
    }
}

fn alert(error: Option<&str>) -> Html {
    html! { @if let Some(m) = error { (notice("error", m)) } }
}

/// A one-button POST form. `confirm` is (question, confirm button label): app.js asks it in a dialog, without JS the form just submits.
fn action_form(
    action: &str,
    class: &str,
    ic: &str,
    label: &str,
    icon_only: bool,
    confirm: Option<(&str, &str)>,
) -> Html {
    html! {
        form.inline method="post" action=(action) data-confirm=[confirm.map(|c| c.0)] data-confirm-label=[confirm.map(|c| c.1)] {
            button class={"btn " (class)} type="submit" aria-label=[icon_only.then_some(label)] title=[icon_only.then_some(label)] {
                (icon(ic))
                @if !icon_only { span { (label) } }
            }
        }
    }
}

fn select_wrap(inner: Html) -> Html {
    html! { div.select { (inner) (icon("chevron-down")) } }
}

/// A number field with its unit inside the field (the unit is also in the label for screen readers).
fn num_field(id: &str, label: &str, unit: &str, value: &str) -> Html {
    html! {
        div.field {
            label for=(id) { (label) span.sr { " (" (unit) " per 100 g)" } }
            div.suffix-wrap {
                input.mono id=(id) name=(id) type="number" inputmode="decimal" min="0" step="any" required value=(value);
                span.suffix aria-hidden="true" { (unit) }
            }
        }
    }
}

// ---------- app shell ----------

/// Which sidebar entry is highlighted.
#[derive(Clone, Copy, PartialEq)]
pub enum Active {
    All,
    Favorites,
    Unfiled,
    Folder(i64),
    Shopping,
    Ingredients,
    Settings,
    None,
}

struct Page {
    title: String,
    active: Active,
    /// True when the page is the active entry itself (`aria-current="page"`), false when it only lives inside it.
    exact: bool,
    crumbs: Vec<(String, Option<String>)>,
    tools: Html,
    status: Option<Html>,
    new_href: String,
}

impl Page {
    fn new(title: &str, active: Active) -> Page {
        Page {
            title: title.into(),
            active,
            exact: true,
            crumbs: Vec::new(),
            tools: Html::default(),
            status: None,
            new_href: "/recipes/new".into(),
        }
    }
}

fn cur(on: bool, exact: bool) -> Option<&'static str> {
    on.then_some(if exact { "page" } else { "true" })
}

fn side_item(
    href: &str,
    ic: &str,
    label: &str,
    count: Option<i64>,
    current: Option<&'static str>,
) -> Html {
    html! {
        a.side-item href=(href) aria-current=[current] {
            (icon(ic))
            span.side-name { (label) }
            @if let Some(n) = count { span.count { (n) } }
        }
    }
}

fn sidebar(sh: &Shell, p: &Page) -> Html {
    let on = |a: Active| p.active == a;
    let next = prefs::next_theme(sh.prefs.theme);
    let (theme_icon, theme_name) = match sh.prefs.theme {
        "light" => ("sun", "Light"),
        "dark" => ("moon", "Dark"),
        _ => ("monitor", "System"),
    };
    let next_name = prefs::THEMES
        .iter()
        .find(|(k, _)| *k == next)
        .map_or("", |(_, l)| *l);
    let theme_label = format!("Theme: {theme_name}. Switch to {next_name}.");
    html! {
        aside.sidebar id="sidebar" {
            div.side-brand {
                a.brand href="/" { (icon_c("logo", "logo")) span { "FoodPal" } }
                button.btn.ghost.icon.drawer-close type="button" aria-label="Close menu" title="Close menu" { (icon("x")) }
            }
            div.side-scroll {
                nav aria-label="Library" {
                    p.side-label { "Library" }
                    (side_item("/", "chef-hat", "All recipes", Some(sh.counts.all), cur(on(Active::All), p.exact)))
                    (side_item("/?fav=1", "star", "Favorites", Some(sh.counts.favorites), cur(on(Active::Favorites), p.exact)))
                    (side_item("/?folder=unfiled", "file", "Unfiled", Some(sh.counts.unfiled), cur(on(Active::Unfiled), p.exact)))
                    (side_item("/shopping", "shopping-cart", "Shopping list", Some(sh.counts.shopping), cur(on(Active::Shopping), p.exact)))
                }
                nav aria-label="Folders" {
                    p.side-label { "Folders" }
                    @for f in &sh.folders {
                        @let here = on(Active::Folder(f.id));
                        (side_item(&format!("/?folder={}", f.id), if here { "folder-open" } else { "folder" }, &f.name, Some(f.count), cur(here, p.exact)))
                    }
                    a.side-item.side-new href="/folders/new" data-new-folder { (icon("folder-plus")) span.side-name { "New folder" } }
                    form.side-newform method="post" action="/folders" hidden {
                        label.sr for="new-folder-name" { "Folder name" }
                        input id="new-folder-name" name="name" required maxlength="60" autocomplete="off" placeholder="Folder name";
                        button.btn.primary.sm type="submit" { "Create" }
                    }
                }
            }
            div.side-bottom {
                (side_item("/ingredients", "carrot", "Ingredients", None, cur(on(Active::Ingredients), p.exact)))
                div.side-row {
                    (side_item("/settings", "settings", "Settings", None, cur(on(Active::Settings), p.exact)))
                    form method="post" action="/settings/appearance" data-theme-toggle {
                        input type="hidden" name="back" value=(sh.back);
                        input type="hidden" name="theme" value=(next);
                        button.theme-btn type="submit" aria-label=(theme_label) title=(theme_label) { (icon(theme_icon)) }
                    }
                }
                @if let Some(u) = &sh.user {
                    div.side-row {
                        (side_item("/settings#account", "user", &u.username, None, None))
                        form method="post" action="/logout" {
                            button.theme-btn type="submit" aria-label="Sign out" title="Sign out" { (icon("log-out")) }
                        }
                    }
                }
            }
        }
    }
}

fn crumbs(items: &[(String, Option<String>)]) -> Html {
    html! {
        nav.crumbs aria-label="Breadcrumb" {
            ol {
                @for (i, (label, href)) in items.iter().enumerate() {
                    li {
                        @if i > 0 { (icon_c("chevron-right", "sep")) }
                        @if i + 1 == items.len() {
                            span aria-current="page" { (label) }
                        } @else if let Some(h) = href {
                            a href=(h) { (label) }
                        } @else {
                            span { (label) }
                        }
                    }
                }
            }
        }
    }
}

/// The HTML document around a page's body: head, appearance settings, icon sprite.
fn document(pf: &Appearance, title: &str, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" data-theme=(pf.theme) data-size=(pf.size) data-density=(pf.density) data-motion=(if pf.reduce_motion { "reduce" } else { "auto" }) {
            head {
                meta charset="utf-8";
                // resizes-content: the on-screen keyboard makes the page shorter instead of covering it (browsers that know it).
                meta name="viewport" content="width=device-width, initial-scale=1, interactive-widget=resizes-content";
                meta name="theme-color" content="#111110"; // the black of the top bar
                title { (title) " - FoodPal" }
                link rel="icon" href=(FAVICON);
                link rel="stylesheet" href="/assets/style.css";
                script src="/assets/app.js" {}
            }
            body {
                (SPRITE)
                (body)
            }
        }
    }
}

fn layout(sh: &Shell, p: Page, body: Html) -> Html {
    document(&sh.prefs, &p.title, html! {
        a.skip href="#main" { "Skip to content" }
        div.app {
            header.mbar {
                button.btn.ghost.icon.menu-btn type="button" aria-label="Open menu" aria-controls="sidebar" aria-expanded="false" { (icon("menu")) }
                a.brand href="/" { (icon_c("logo", "logo")) span { "FoodPal" } }
                a.btn.primary.icon href=(p.new_href) aria-label="New recipe" title="New recipe" { (icon("plus")) }
            }
            (sidebar(sh, &p))
            div.backdrop hidden {}
            div.main-col {
                div.toolbar {
                    (crumbs(&p.crumbs))
                    div.tools { (p.tools) }
                }
                main id="main" class="content" tabindex="-1" { (body) }
                @if let Some(s) = &p.status { footer.statusbar { (s) } }
            }
        }
    })
}

/// The sign-in page: a card in the middle of the screen, no sidebar (there is nothing to open yet).
/// `username` refills the field after a failed attempt.
pub fn login(pf: &Appearance, error: Option<&str>, username: &str, next: &str) -> Html {
    document(pf, "Sign in", html! {
        main.login id="main" {
            form.login-card method="post" action="/login" {
                div.login-brand { (icon_c("logo", "logo")) h1 { "FoodPal" } }
                p.muted { "Sign in to continue." }
                (alert(error))
                input type="hidden" name="next" value=(next);
                div.field {
                    label for="username" { "Username" }
                    input id="username" name="username" required maxlength=(crate::auth::USERNAME_MAX) value=(username)
                        autofocus[username.is_empty()] autocomplete="username" autocapitalize="none" spellcheck="false";
                }
                div.field {
                    label for="password" { "Password" }
                    input id="password" name="password" type="password" required maxlength=(crate::auth::PASSWORD_MAX)
                        autofocus[!username.is_empty()] autocomplete="current-password";
                }
                button.btn.primary.block type="submit" { (icon("log-in")) span { "Sign in" } }
                a.btn.ghost.block href="/forgot-password" { (icon("key-round")) span { "Forgot password?" } }
                p.hint { "No account? Ask the person who runs this FoodPal to add you." }
            }
        }
    })
}

/// What to do without a password. FoodPal sends no email, so a new one comes from an admin, or for an admin from
/// the server's `reset-password` command.
pub fn forgot_password(pf: &Appearance) -> Html {
    document(pf, "Forgot password", html! {
        main.login id="main" {
            div.login-card {
                div.login-brand { (icon_c("logo", "logo")) h1 { "Forgot password?" } }
                p.muted { "FoodPal sends no email, so a new password comes from an admin of this FoodPal." }
                section.forgot {
                    h2 { "Ask an admin" }
                    p {
                        "They open " b { "Settings › People" } ", choose " b { "Set password" } " next to your username "
                        "and give you the new password. Sign in with it, then choose your own in " b { "Settings › Account" } "."
                    }
                }
                section.forgot {
                    h2 { "Are you the admin?" }
                    p { "Run this on the server with your username. It prints a new password." }
                    code.cmd { "docker compose exec -u foodpal foodpal foodpal reset-password yourname" }
                    p { "Without Docker: " code { "foodpal reset-password yourname" } }
                }
                a.btn.block href="/login" { (icon("log-in")) span { "Back to sign in" } }
            }
        }
    })
}

/// The first start: whoever has the setup code from FoodPal's log creates the admin account.
pub fn setup(pf: &Appearance, error: Option<&str>, username: &str) -> Html {
    document(pf, "Set up", html! {
        main.login id="main" {
            form.login-card method="post" action="/setup" {
                div.login-brand { (icon_c("logo", "logo")) h1 { "Welcome to FoodPal" } }
                p.muted { "Create the admin account. You can add other people later in Settings." }
                (alert(error))
                div.field {
                    label for="code" { "Setup code" }
                    input.mono id="code" name="code" required maxlength="40" autocomplete="off" autocapitalize="characters" spellcheck="false"
                        autofocus placeholder="ABCD-EFGH-JKLM" aria-describedby="code-help";
                    p.hint id="code-help" {
                        "FoodPal prints it in its log when it starts. With Docker: " code { "docker compose logs foodpal" } "."
                    }
                }
                (new_account_fields(username))
                button.btn.primary.block type="submit" { (icon("user-plus")) span { "Create admin account" } }
            }
        }
    })
}

/// Username, password and its repetition, for a new account.
fn new_account_fields(username: &str) -> Html {
    html! {
        div.field {
            label for="username" { "Username" }
            input id="username" name="username" required maxlength=(crate::auth::USERNAME_MAX) pattern="[A-Za-z0-9._\\-]+" value=(username)
                autocomplete="username" autocapitalize="none" spellcheck="false" aria-describedby="username-help";
            p.hint id="username-help" { "Letters, digits, dots, dashes or underscores." }
        }
        div.field {
            label for="password" { "Password" }
            input id="password" name="password" type="password" required minlength=(crate::auth::PASSWORD_MIN) maxlength=(crate::auth::PASSWORD_MAX)
                autocomplete="new-password" aria-describedby="password-help";
            p.hint id="password-help" { "At least 8 characters." }
        }
        div.field {
            label for="confirm" { "Repeat password" }
            input id="confirm" name="confirm" type="password" required minlength=(crate::auth::PASSWORD_MIN) maxlength=(crate::auth::PASSWORD_MAX)
                autocomplete="new-password";
        }
    }
}

fn new_recipe_button(href: &str) -> Html {
    html! { a.btn.primary.new-btn href=(href) { (icon("plus")) span { "New recipe" } } }
}

/// A global recipe search (used on pages without their own list controls).
fn plain_search() -> Html {
    html! {
        form.search-form method="get" action="/" role="search" {
            label.search {
                span.sr { "Search recipes or ingredients" }
                (icon("search"))
                input type="search" name="q" placeholder="Search recipes or ingredients" autocomplete="off";
                kbd { "/" }
            }
            button.sr type="submit" tabindex="-1" { "Search" }
        }
    }
}

// ---------- recipe list ----------

/// Where a recipe's photo is served; the version makes a changed photo a new URL (the old one is cached for a year).
fn photo_url(id: i64, version: i64) -> String {
    format!("/recipes/{id}/photo?v={version}")
}

/// The recipe's photo cropped to fill its box, or the chef's hat when it has none. The image is decoration here: the link names the recipe.
fn thumb(r: &Recipe) -> Html {
    html! {
        @if let Some(v) = r.photo_version {
            img src=(photo_url(r.id, v)) alt="" loading="lazy" decoding="async";
        } @else {
            (icon("chef-hat"))
        }
    }
}

fn recipe_row(sh: &Shell, c: &Card, folder_col: bool) -> Html {
    let r = &c.recipe;
    let folder = r.folder_id.and_then(|id| sh.folder(id));
    html! {
        li {
            a.row href={"/recipes/" (r.id)} {
                span.c-name {
                    span class={"ico" @if r.photo_version.is_some() { " photo" }} { (thumb(r)) }
                    span.nm { (r.title) }
                    @if r.favorite { span.fav role="img" aria-label="Favorite" { (icon_c("star", "fill")) } }
                }
                @if folder_col {
                    span.c-folder { @if let Some(f) = folder { (icon("folder")) span { (f.name) } } }
                }
                span.c-serv.mono { (r.servings) span.sr { " " (servings_label(r.servings)) } }
                span.c-kcal.mono { (fmt_qty(c.kcal.round())) span.u { " kcal" } }
                span.c-all { (chips(&c.allergens, Some(3))) }
            }
        }
    }
}

fn folder_row(f: &Folder) -> Html {
    html! {
        li {
            a.row.folder href={"/?folder=" (f.id)} {
                span.c-name { span.ico.folder { (icon_c("folder", "fill")) } span.nm { (f.name) } }
                span.c-count { (counted(f.count, "recipe", "recipes")) }
            }
        }
    }
}

fn recipe_tile(sh: &Shell, c: &Card, folder_col: bool) -> Html {
    let r = &c.recipe;
    let folder = r
        .folder_id
        .and_then(|id| sh.folder(id))
        .filter(|_| folder_col);
    html! {
        li {
            a.tile href={"/recipes/" (r.id)} {
                span class={"tile-ico" @if r.photo_version.is_some() { " photo" }} { (thumb(r)) @if r.favorite { span.fav role="img" aria-label="Favorite" { (icon_c("star", "fill")) } } }
                span.tile-name { (r.title) }
                span.tile-meta {
                    span { span.mono { (r.servings) } " " (servings_label(r.servings)) }
                    span { span.mono { (fmt_qty(c.kcal.round())) } " kcal" }
                }
                @if let Some(f) = folder { span.tile-folder { (icon("folder")) span { (f.name) } } }
                (chips(&c.allergens, Some(3)))
            }
        }
    }
}

fn folder_tile(f: &Folder) -> Html {
    html! {
        li {
            a.tile.folder href={"/?folder=" (f.id)} {
                span.tile-ico { (icon_c("folder", "fill")) }
                span.tile-text {
                    span.tile-name { (f.name) }
                    span.tile-meta { (counted(f.count, "recipe", "recipes")) }
                }
            }
        }
    }
}

fn view_toggle(q: &ListQuery, current: &str) -> Html {
    html! {
        div.seg role="group" aria-label="View" {
            @for (key, label) in [("list", "List"), ("grid", "Grid")] {
                a.seg-item href=(q.with(|c| c.view = Some(key)).href()) aria-current=[(current == key).then_some("true")] aria-label=(format!("{label} view")) title=(format!("{label} view")) {
                    (icon(if key == "list" { "list" } else { "grid" }))
                }
            }
        }
    }
}

fn empty_state(title: &str, text: &str, action: Html) -> Html {
    html! {
        div.empty {
            (art("folder"))
            h2 { (title) }
            p.muted { (text) }
            (action)
        }
    }
}

pub fn index(sh: &Shell, q: &ListQuery, cards: &[Card]) -> Html {
    let grid = q.view.unwrap_or(sh.prefs.view) == "grid";
    let folder = if let Scope::Folder(id) = q.scope {
        sh.folder(id)
    } else {
        None
    };
    let filtering = !q.q.is_empty() || !q.free_of.is_empty();
    let show_folders = q.scope == Scope::All && !filtering && !sh.folders.is_empty();
    let folder_col = matches!(q.scope, Scope::All | Scope::Favorites);
    let (title, head_icon) = match (q.scope, folder) {
        (Scope::Folder(_), Some(f)) => (f.name.clone(), "folder-open"),
        (Scope::Favorites, _) => ("Favorites".to_string(), "star"),
        (Scope::Unfiled, _) => ("Unfiled".to_string(), "file"),
        _ => ("All recipes".to_string(), "chef-hat"),
    };
    let new_href = match q.scope {
        Scope::Folder(id) => format!("/recipes/new?folder={id}"),
        _ => "/recipes/new".to_string(),
    };

    let mut page = Page::new(
        &title,
        match q.scope {
            Scope::All => Active::All,
            Scope::Favorites => Active::Favorites,
            Scope::Unfiled => Active::Unfiled,
            Scope::Folder(id) => Active::Folder(id),
        },
    );
    page.new_href = new_href.clone();
    page.crumbs.push(("Library".into(), Some("/".into())));
    if q.scope != Scope::All {
        let scope_only = ListQuery {
            scope: q.scope,
            ..Default::default()
        };
        page.crumbs.push((title.clone(), Some(scope_only.href())));
    }
    if !q.q.is_empty() {
        page.crumbs
            .push((format!("Results for \u{201c}{}\u{201d}", q.q), None));
    }
    if q.scope == Scope::All && q.q.is_empty() {
        page.crumbs[0].1 = None;
    }

    let favorites = cards.iter().filter(|c| c.recipe.favorite).count() as i64;
    page.status = Some(html! {
        (counted(cards.len() as i64, "recipe", "recipes"))
        @if q.scope != Scope::Favorites && favorites > 0 { " \u{b7} " (counted(favorites, "favorite", "favorites")) }
        @if show_folders { " \u{b7} " (counted(sh.folders.len() as i64, "folder", "folders")) }
    });

    let filter_count = q.free_of.len();
    page.tools = html! {
        form.search-form method="get" action="/" role="search" {
            @match q.scope {
                Scope::Folder(id) => { input type="hidden" name="folder" value=(id); }
                Scope::Unfiled => { input type="hidden" name="folder" value="unfiled"; }
                Scope::Favorites => { input type="hidden" name="fav" value="1"; }
                Scope::All => {}
            }
            @if let Some(v) = q.view { input type="hidden" name="view" value=(v); }
            label.search {
                span.sr { "Search recipes or ingredients" }
                (icon("search"))
                input type="search" name="q" value=(q.q) placeholder="Search recipes or ingredients" autocomplete="off";
                kbd { "/" }
            }
            button.sr type="submit" tabindex="-1" { "Search" }
            details.menu.filter open[false] {
                summary.btn.filter-btn {
                    (icon("filter"))
                    span.lbl { "Filter" }
                    @if filter_count > 0 { span.badge { (filter_count) span.sr { " active" } } }
                }
                div.menu-panel {
                    p.menu-title { "Hide recipes containing" }
                    (allergen_toggles("free_of", &q.free_of))
                    div.menu-actions {
                        @if filter_count > 0 { a.btn.ghost.sm href=(q.with(|c| c.free_of.clear()).href()) { "Clear" } }
                        button.btn.primary.sm type="submit" { "Apply filter" }
                    }
                }
            }
        }
        (view_toggle(q, if grid { "grid" } else { "list" }))
        (new_recipe_button(&new_href))
    };

    let total_label = format!(
        "{} in this view",
        plural(cards.len() as i64, "recipe", "recipes")
    );
    let body = html! {
        header.pagehead {
            div.ph-title {
                span.ph-ico { (icon_c(head_icon, if folder.is_some() { "fill" } else { "" })) }
                div {
                    h1 { (title) }
                    p.muted aria-label=(total_label) {
                        @if show_folders { (counted(sh.folders.len() as i64, "folder", "folders")) " \u{b7} " }
                        (counted(cards.len() as i64, "recipe", "recipes"))
                    }
                }
            }
            @if let Some(f) = folder {
                div.ph-actions {
                    details.menu.rename {
                        summary.btn.ghost { (icon("pencil")) span { "Rename" } }
                        div.menu-panel {
                            form.stack method="post" action={"/folders/" (f.id)} {
                                div.field {
                                    label for="rename-name" { "Folder name" }
                                    input id="rename-name" name="name" required maxlength="60" autocomplete="off" value=(f.name);
                                }
                                div.menu-actions { button.btn.primary.sm type="submit" { "Save name" } }
                            }
                        }
                    }
                    (action_form(
                        &format!("/folders/{}/delete", f.id), "ghost danger", "trash", "Delete", false,
                        Some((&format!("Delete folder \u{201c}{}\u{201d}? Its recipes move to Unfiled.", f.name), "Delete folder")),
                    ))
                }
            }
        }
        @if !q.free_of.is_empty() {
            div.active-filters {
                span.muted { "Without" }
                @for (key, label) in ALLERGENS {
                    @if q.free_of.contains(&key) {
                        a.fchip href=(q.with(|c| c.free_of.retain(|a| *a != key)).href()) aria-label=(format!("Remove filter: {label}")) title="Remove filter" { (label) (icon("x")) }
                    }
                }
                a.link href=(q.with(|c| c.free_of.clear()).href()) { "Clear all" }
            }
        }
        @if cards.is_empty() && !show_folders {
            @if filtering {
                (empty_state("No recipes match", "Try another search or fewer allergen filters.", html! {
                    div.empty-actions {
                        @if q.scope != Scope::All { a.btn href=(q.with(|c| c.scope = Scope::All).href()) { "Search all recipes" } }
                        a.btn href=(ListQuery { scope: q.scope, ..Default::default() }.href()) {
                            @if q.q.is_empty() { "Clear filters" } @else if q.free_of.is_empty() { "Clear search" } @else { "Clear search and filters" }
                        }
                    }
                }))
            } @else {
                @match q.scope {
                    Scope::Folder(_) => {
                        (empty_state("This folder is empty", "Add a recipe here, or move one in from its page.", new_recipe_button(&new_href)))
                    }
                    Scope::Favorites => {
                        (empty_state("No favorites yet", "Open a recipe and press Favorite to keep it close.", html! { a.btn href="/" { "Browse recipes" } }))
                    }
                    Scope::Unfiled => {
                        (empty_state("Nothing unfiled", "Every recipe lives in a folder.", html! { a.btn href="/" { "Browse recipes" } }))
                    }
                    Scope::All => {
                        (empty_state("No recipes yet", "Create your first recipe and it will show up here.", new_recipe_button(&new_href)))
                    }
                }
            }
        } @else if grid {
            @if show_folders { ul.tiles.folder-tiles { @for f in &sh.folders { (folder_tile(f)) } } }
            @if !cards.is_empty() { ul.tiles { @for c in cards { (recipe_tile(sh, c, folder_col)) } } }
        } @else {
            div class={"rows-wrap" @if folder_col { " has-folder" }} {
                div.rows-head aria-hidden="true" {
                    span { "Name" }
                    @if folder_col { span { "Folder" } }
                    span.r { "Servings" }
                    span.r { "kcal / serving" }
                    span { "Allergens" }
                }
                ul.rows {
                    @if show_folders { @for f in &sh.folders { (folder_row(f)) } }
                    @for c in cards { (recipe_row(sh, c, folder_col)) }
                }
            }
        }
        @if cards.is_empty() && show_folders {
            (empty_state("No recipes yet", "Create your first recipe, or open a folder to add one there.", new_recipe_button(&new_href)))
        }
    };
    layout(sh, page, body)
}

// ---------- recipe form ----------

fn ing_row(r: &RowForm, ings: &[Ingredient]) -> Html {
    html! {
        div.ing-row {
            div.combo data-combo {
                (select_wrap(html! {
                    select name="ingredient_id" aria-label="Ingredient" {
                        option value="" { "Choose ingredient" }
                        @for i in ings { option value=(i.id) selected[r.ingredient_id == i.id.to_string()] { (i.name) } }
                    }
                }))
            }
            input.mono name="quantity" type="number" inputmode="decimal" min="0" step="any" placeholder="Qty" aria-label="Quantity" value=(r.quantity);
            div.select.unit-sel {
                select name="unit" aria-label="Unit" {
                    @for u in UNITS { option value=(u) selected[r.unit == u] { (u) } }
                }
                (icon("chevron-down"))
            }
            input.ing-note name="note" maxlength="100" placeholder="note, e.g. chopped" aria-label="Note" autocomplete="off" value=(r.note);
            button.btn.ghost.icon.remove type="button" aria-label="Remove ingredient" title="Remove ingredient" { (icon("x")) }
        }
    }
}

/// One step block of the editor. Without script it is a plain textarea: the move, delete and drag controls are `js-only`.
/// `spare` marks the empty block added for the no-script page; script drops it when there are other blocks.
fn step_block(n: usize, body: &str, spare: bool) -> Html {
    let btn = |act: &str, label: &str, ic: &str| {
        html! { button.btn.ghost.icon.sm type="button" data-step=(act) aria-label=(label) title=(label) { (icon(ic)) } }
    };
    html! {
        li.step-block data-spare[spare] {
            span.step-grip.js-only aria-hidden="true" title="Drag to reorder" { (icon("grip-vertical")) }
            span.step-n aria-hidden="true" { (n) }
            textarea name="step" rows="3" maxlength="5000" aria-label=(format!("Step {n}")) { (body) }
            div.step-tools.js-only {
                (btn("up", "Move up", "arrow-up"))
                (btn("down", "Move down", "arrow-down"))
                (btn("delete", "Delete step", "trash"))
            }
        }
    }
}

/// Ingredient data for the combobox. Also served by `/api/ingredients`.
pub fn ingredient_data(ings: &[Ingredient]) -> Value {
    let abbr = |key: &str| match key {
        "gluten" => "Glu",
        "crustaceans" => "Cru",
        "eggs" => "Egg",
        "fish" => "Fish",
        "peanuts" => "Pea",
        "soy" => "Soy",
        "milk" => "Milk",
        "nuts" => "Nut",
        "celery" => "Cel",
        "mustard" => "Mus",
        "sesame" => "Ses",
        "sulphites" => "Sul",
        "lupin" => "Lup",
        _ => "Mol",
    };
    json!({
        "ingredients": ings.iter().map(|i| json!({"id": i.id, "name": i.name, "kcal": i.kcal, "allergens": i.allergens})).collect::<Vec<_>>(),
        "allergens": ALLERGENS.iter().map(|(k, l)| json!([k, l, abbr(k)])).collect::<Vec<_>>(),
    })
}

/// JSON for a `<script type="application/json">` block: `<` is escaped so no string can close the tag.
fn json_for_script(v: &Value) -> Html {
    // XSS-SAFETY: serde_json escapes quotes and control characters; every `<` becomes <, so "</script>" and "<!--" cannot appear.
    Html::from_already_escaped(v.to_string().replace('<', "\\u003c"))
}

/// The recipe form. `photo` is (recipe id, photo version) when editing a saved recipe: the page then also has the photo card.
pub fn recipe_form(
    sh: &Shell,
    action: &str,
    heading: &str,
    f: &RecipeForm,
    ings: &[Ingredient],
    error: Option<&str>,
    photo: Option<(i64, Option<i64>)>,
) -> Html {
    let editing = action != "/recipes";
    let folder = f.folder_id.parse::<i64>().ok().and_then(|id| sh.folder(id));
    let cancel = if editing {
        action.to_string()
    } else {
        folder.map_or("/".to_string(), |fo| format!("/?folder={}", fo.id))
    };
    let mut page = Page::new(
        heading,
        folder.map_or(Active::All, |fo| Active::Folder(fo.id)),
    );
    page.exact = false;
    page.crumbs.push(("Library".into(), Some("/".into())));
    if let Some(fo) = folder {
        page.crumbs
            .push((fo.name.clone(), Some(format!("/?folder={}", fo.id))));
    }
    if editing {
        page.crumbs.push((f.title.clone(), Some(cancel.clone())));
        page.crumbs.push(("Edit".into(), None));
    } else {
        page.crumbs.push((heading.into(), None));
    }
    let body = html! {
        h1.page-title { (heading) }
        (alert(error))
        @if ings.is_empty() {
            (notice("info", "There are no ingredients yet. Create an ingredient first, then add it to a recipe."))
            p { a.btn href="/ingredients/new" { (icon("plus")) span { "New ingredient" } } }
        }
        div.form-grid.recipe-grid {
            @if let Some((id, version)) = photo { (photo_card(id, version)) }
            form.recipe-form method="post" action=(action) {
                div.fg-a {
                    section.card {
                        div.field {
                            label for="title" { "Title" }
                            input id="title" name="title" required maxlength="200" value=(f.title);
                        }
                        div.field {
                            label for="description" { "Description" span.hint { " optional" } }
                            textarea.short id="description" name="description" rows="3" maxlength="500" placeholder="A line or two about the dish" { (f.description) }
                        }
                        div.grid-2 {
                            div.field {
                                label for="servings" { "Servings" }
                                input.mono id="servings" name="servings" type="number" inputmode="numeric" min="1" max="1000" step="1" required value=(f.servings);
                            }
                            div.field {
                                label for="folder_id" { "Folder" }
                                (select_wrap(html! {
                                    select id="folder_id" name="folder_id" {
                                        option value="" { "Unfiled" }
                                        @for fo in &sh.folders { option value=(fo.id) selected[f.folder_id == fo.id.to_string()] { (fo.name) } }
                                    }
                                }))
                            }
                        }
                    }
                    section.card aria-labelledby="details-title" {
                        div.card-head {
                            h2 id="details-title" { (icon("clock")) "Time and source" span.sub { "optional" } }
                        }
                        div.grid-2 {
                            div.field {
                                label for="prep_minutes" { "Prep time" }
                                div.suffix-wrap {
                                    input.mono id="prep_minutes" name="prep_minutes" type="number" inputmode="numeric" min="0" max="1440" step="1" value=(f.prep_minutes);
                                    span.suffix aria-hidden="true" { "min" }
                                }
                            }
                            div.field {
                                label for="cook_minutes" { "Cook time" }
                                div.suffix-wrap {
                                    input.mono id="cook_minutes" name="cook_minutes" type="number" inputmode="numeric" min="0" max="1440" step="1" value=(f.cook_minutes);
                                    span.suffix aria-hidden="true" { "min" }
                                }
                            }
                        }
                        div.field {
                            label for="source_url" { "Source" }
                            input id="source_url" name="source_url" type="url" maxlength="500" placeholder="https://example.com/recipe" autocomplete="off" value=(f.source_url);
                            p.hint { "Where the recipe comes from. Only web addresses starting with http:// or https://." }
                        }
                    }
                }
                div.fg-b {
                    section.card.ing-card aria-labelledby="ing-title" {
                        div.card-head {
                            h2 id="ing-title" { (icon("carrot")) "Ingredients" }
                        }
                        div id="rows" { @for r in &f.rows { (ing_row(r, ings)) } }
                        button.btn.ghost id="add" type="button" { (icon("plus")) span { "Add ingredient" } }
                    }
                    section.card.steps-card aria-labelledby="steps-title" {
                        div.card-head {
                            h2 id="steps-title" { (icon("list")) "Steps" }
                        }
                        ol.step-list id="step-list" aria-labelledby="steps-title" {
                            @for (i, body) in f.steps.iter().enumerate() { (step_block(i + 1, body, false)) }
                            @if f.steps.last().is_none_or(|b| !b.trim().is_empty()) { (step_block(f.steps.len() + 1, "", true)) }
                        }
                        div.step-add.js-only {
                            button.btn.ghost id="add-step" type="button" { (icon("plus")) span { "Add step" } }
                        }
                        div.step-link.js-only {
                            p.hint { "Click an ingredient to link it. Linked ingredients show their amount." }
                            div.step-chips id="step-chips" {}
                        }
                        div.sr id="step-status" role="status" {}
                    }
                }
                div.form-actions {
                    button.btn.primary type="submit" { (icon("check")) span { "Save recipe" } }
                    a.btn href=(cancel) { "Cancel" }
                }
            }
        }
        template id="row-tpl" { (ing_row(&RowForm::default(), ings)) }
        template id="step-tpl" { (step_block(0, "", false)) }
        script type="application/json" id="ingredients-data" { (json_for_script(&ingredient_data(ings))) }
    };
    layout(sh, page, body)
}

// ---------- recipe view ----------

/// Share of energy from protein, fat and carbs (4, 9 and 4 kcal per gram), in percent.
fn macro_split(protein: f64, fat: f64, carbs: f64) -> Option<[f64; 3]> {
    let kcal = [protein * 4.0, fat * 9.0, carbs * 4.0];
    let sum: f64 = kcal.iter().sum();
    (sum > 0.0).then(|| kcal.map(|k| k / sum * 100.0))
}

// ---------- photos ----------

/// A one-off message above a recipe page.
pub enum Flash<'a> {
    /// This many ingredients were just put on the shopping list.
    Added(i64),
    Error(&'a str),
}

fn flash(f: &Flash) -> Html {
    match f {
        Flash::Added(0) => html! {
            div.notice.info role="status" { (icon("info")) span { "This recipe has no ingredients to add. " a href="/shopping" { "View shopping list" } } }
        },
        Flash::Added(n) => html! {
            div.notice.success role="status" { (icon("circle-check")) span { "Added " (plural(*n, "item", "items")) " to your shopping list. " a href="/shopping" { "View shopping list" } } }
        },
        Flash::Error(m) => notice("error", m),
    }
}

/// The upload form of a photo: a label that looks like a button (or a drop zone) around the file input.
/// With script a chosen file is sent at once; without it the "Upload" button does that.
/// `from` says which page to come back to. `live` forms are sent by script without leaving the page.
fn photo_upload(id: i64, from: &str, label: &str, class: &str, live: bool) -> Html {
    html! {
        form.photo-form method="post" action={"/recipes/" (id) "/photo"} enctype="multipart/form-data" data-live[live] {
            input type="hidden" name="from" value=(from);
            label class={"file-btn " (class)} title=(label) {
                (icon("image-plus"))
                span.file-label { (label) }
                input type="file" name="photo" accept="image/jpeg,image/png,image/webp" required;
            }
            button.btn.primary.upload type="submit" { (icon("upload")) span { "Upload" } }
        }
    }
}

fn photo_remove(id: i64, from: &str, live: bool, hidden: bool) -> Html {
    html! {
        form.inline.photo-remove method="post" action={"/recipes/" (id) "/photo/delete"} hidden[hidden] data-live[live]
            data-confirm="Remove this photo? The rest of the recipe stays as it is." data-confirm-label="Remove photo" {
            input type="hidden" name="from" value=(from);
            button.btn.danger type="submit" title="Remove photo" { (icon("trash")) span { "Remove photo" } }
        }
    }
}

/// The photo card of the edit page, outside the recipe form (a file cannot ride along with it). Script updates it in
/// place, so a photo can be changed without losing what was typed in the form below.
fn photo_card(id: i64, version: Option<i64>) -> Html {
    html! {
        section.card.photo-card aria-labelledby="photo-title" data-photo-card data-photo-src={"/recipes/" (id) "/photo"} {
            div.card-head { h2 id="photo-title" { (icon("image")) "Photo" } }
            div.photo-row {
                div.photo-thumb {
                    img src=[version.map(|v| photo_url(id, v))] alt="Current photo" hidden[version.is_none()];
                    span.ph hidden[version.is_some()] { (icon("image")) }
                }
                div.photo-actions {
                    (photo_upload(id, "edit", if version.is_some() { "Change photo" } else { "Add photo" }, "dropzone", true))
                    (photo_remove(id, "edit", true, version.is_none()))
                }
            }
            p.hint { "JPEG, PNG or WebP, up to 5 MB. Changing the photo does not touch the form below." }
        }
    }
}

// ---------- recipe view ----------

/// "45 min", "1 h 15 min", "2 h".
pub fn minutes_label(m: i64) -> String {
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// The parts of the time line: Prep and Cook when set (above 0), and Total when there are both.
fn time_parts(prep: Option<i64>, cook: Option<i64>) -> Vec<(&'static str, String)> {
    let (prep, cook) = (prep.filter(|m| *m > 0), cook.filter(|m| *m > 0));
    let mut parts = Vec::new();
    if let Some(m) = prep {
        parts.push(("Prep", minutes_label(m)));
    }
    if let Some(m) = cook {
        parts.push(("Cook", minutes_label(m)));
    }
    if let (Some(p), Some(c)) = (prep, cook) {
        parts.push(("Total", minutes_label(p + c)));
    }
    parts
}

/// The host of a http(s) address ("example.com"), or None for anything else (no scheme, javascript:, no host, spaces ...).
/// Used both to check a source address when it is saved and to show it.
pub fn url_host(url: &str) -> Option<String> {
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        url.get(..scheme.len())
            .filter(|s| s.eq_ignore_ascii_case(scheme))
            .map(|_| &url[scheme.len()..])
    })?;
    // Browsers read `\` as `/`, so "https://evil.example\@trusted.example" would show one host and open another.
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?; // drop "user:password@"
    let host = match host_port.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?, // [::1]:8080
        None => host_port.split(':').next()?,
    };
    let host = host.trim_end_matches('.');
    let valid = !host.is_empty() && host.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if !valid {
        return None;
    }
    // A non-ASCII name is shown as the browser resolves it ("xn--..."), so "аpple.com" with a Cyrillic "а" cannot pass
    // as apple.com.
    if host.is_ascii() { Some(host.to_lowercase()) } else { idna::domain_to_ascii(host).ok() }
}

/// A step's text cut into plain text and ingredient links.
enum Piece<'a> {
    Text(&'a str),
    Link(&'a Item),
}

/// Splits a step at its `{Ingredient}` tokens. A token naming one of the recipe's ingredients (ignoring case and
/// surrounding spaces) becomes a link; any other `{text}` becomes plain text without the braces; a `{` with no `}`
/// after it stays as it is.
// shortcut: links are by name, so renaming an ingredient turns its links into plain text.
// shortcut: two rows with the same ingredient link to the first row.
fn step_pieces<'a>(body: &'a str, items: &'a [Item]) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    // Each name is lowercased once, not once per {token}: a long step with many tokens stays cheap. The first row wins.
    let mut by_name = HashMap::new();
    if body.contains('{') {
        for i in items.iter().rev() {
            by_name.insert(i.ingredient.name.to_lowercase(), i);
        }
    }
    let mut rest = body;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open + 1..].find('}') else { break };
        let name = &rest[open + 1..open + 1 + len];
        let key = name.trim().to_lowercase();
        out.push(Piece::Text(&rest[..open]));
        out.push(match by_name.get(&key) {
            Some(item) => Piece::Link(item),
            None => Piece::Text(name),
        });
        rest = &rest[open + len + 2..];
    }
    out.push(Piece::Text(rest));
    out
}

/// A link shows the ingredient with its amount for `n` servings, like the ingredient list does.
fn step_piece(p: &Piece, base_servings: i64, n: i64) -> Html {
    match p {
        Piece::Text(t) => html! { (t) },
        Piece::Link(i) => html! {
            span.ing-ref {
                (i.ingredient.name) " "
                span.ing-amt { (fmt_qty(nutrition::scale(i.quantity, base_servings, n))) " " (i.unit) }
            }
        },
    }
}

/// `n` is the number of servings to display (quantities and totals are rescaled to it).
pub fn recipe(
    sh: &Shell,
    r: &Recipe,
    items: &[Item],
    n: i64,
    allergens: &[&str],
    notice_above: Option<Flash>,
) -> Html {
    let base = nutrition::totals(items);
    let whole = base.scaled(n as f64 / r.servings as f64);
    let per = base.scaled(1.0 / r.servings as f64);
    let id = r.id;
    let one = |v: f64| fmt_qty((v * 10.0).round() / 10.0);
    let folder = r.folder_id.and_then(|fid| sh.folder(fid));
    let split = macro_split(per.protein, per.fat, per.carbs);
    let times = time_parts(r.prep_minutes, r.cook_minutes);
    let source = url_host(&r.source_url);
    let missing = nutrition::uncounted(items);

    let mut page = Page::new(
        &r.title,
        folder.map_or(Active::All, |f| Active::Folder(f.id)),
    );
    page.exact = false;
    page.crumbs.push(("Library".into(), Some("/".into())));
    if let Some(f) = folder {
        page.crumbs
            .push((f.name.clone(), Some(format!("/?folder={}", f.id))));
        page.new_href = format!("/recipes/new?folder={}", f.id);
    }
    page.crumbs.push((r.title.clone(), None));
    page.tools = html! { (plain_search()) (new_recipe_button(&page.new_href)) };
    page.status = Some(html! {
        (counted(items.len() as i64, "ingredient", "ingredients"))
        " \u{b7} " (counted(r.steps.len() as i64, "step", "steps"))
    });

    // (label, unit, per serving, whole recipe at `n` servings, colour key)
    let stats = [
        ("Calories", "kcal", per.kcal.round(), whole.kcal.round(), "k"),
        ("Protein", "g", per.protein, whole.protein, "p"),
        ("Fat", "g", per.fat, whole.fat, "f"),
        ("Carbs", "g", per.carbs, whole.carbs, "c"),
    ];
    let move_options = html! {
        option value="" selected[r.folder_id.is_none()] { "Unfiled" }
        @for f in &sh.folders { option value=(f.id) selected[r.folder_id == Some(f.id)] { (f.name) } }
    };
    let body = html! {
        @if let Some(f) = &notice_above { (flash(f)) }
        article.doc {
            @if let Some(v) = r.photo_version {
                figure.hero {
                    img src=(photo_url(id, v)) alt=(format!("Photo of {}", r.title));
                    figcaption.hero-actions {
                        (photo_upload(id, "view", "Change photo", "btn hero-btn", false))
                        (photo_remove(id, "view", false, false))
                    }
                }
            }
            header.doc-head {
                h1 { (r.title) @if r.favorite { span.fav role="img" aria-label="Favorite" { (icon_c("star", "fill")) } } }
                @if !r.description.is_empty() { p.doc-desc { (r.description) } }
                p.doc-meta {
                    span { span.mono { (n) } " " (servings_label(n)) }
                    span { span.mono { (fmt_qty(per.kcal.round())) } " kcal/serving" }
                    @if !times.is_empty() {
                        span.times {
                            (icon("clock"))
                            @for (i, (label, value)) in times.iter().enumerate() {
                                @if i > 0 { span.dot aria-hidden="true" { "\u{b7}" } }
                                span { (label) " " span.mono { (value) } }
                            }
                        }
                    }
                    span { (icon("folder")) @if let Some(f) = folder { a href={"/?folder=" (f.id)} { (f.name) } } @else { "Unfiled" } }
                    @if let Some(host) = &source {
                        span.source { (icon("external")) "Source: " a href=(r.source_url) rel="noopener noreferrer nofollow" target="_blank" { (host) } }
                    }
                }
                div.doc-actions {
                    a.btn.primary href={"/recipes/" (id) "/edit"} { (icon("pencil")) span { "Edit" } }
                    form.inline method="post" action={"/recipes/" (id) "/favorite"} {
                        button.btn type="submit" aria-pressed=(if r.favorite { "true" } else { "false" }) {
                            (icon_c("star", if r.favorite { "fill on" } else { "" }))
                            span { "Favorite" }
                        }
                    }
                    (action_form(&format!("/recipes/{id}/clone"), "", "copy", "Clone", false, None))
                    form.inline method="post" action={"/recipes/" (id) "/shop"} {
                        input type="hidden" name="servings" value=(n);
                        button.btn type="submit" title=(format!("Add the ingredients for {n} {} to your shopping list", servings_label(n))) {
                            (icon("shopping-cart")) span { "Add to shopping list" }
                        }
                    }
                    @if r.photo_version.is_none() { (photo_upload(id, "view", "Add photo", "btn", false)) }
                    button.btn.js-only type="button" data-print { (icon("printer")) span { "Print" } }
                    details.menu.move-menu {
                        summary.btn { (icon("folder-input")) span { "Move to\u{2026}" } }
                        div.menu-panel {
                            form.stack method="post" action={"/recipes/" (id) "/move"} {
                                div.field {
                                    label for="move-folder" { "Folder" }
                                    (select_wrap(html! { select id="move-folder" name="folder_id" { (move_options) } }))
                                }
                                div.menu-actions { button.btn.primary.sm type="submit" { "Move" } }
                            }
                        }
                    }
                    span.push {
                        (action_form(
                            &format!("/recipes/{id}/delete"), "danger", "trash", "Delete", false,
                            Some((&format!("Delete \u{201c}{}\u{201d}? This cannot be undone.", r.title), "Delete recipe")),
                        ))
                    }
                }
            }
            div.doc-grid {
                div.doc-main {
                    section aria-labelledby="ingredients-h" {
                        h2 id="ingredients-h" { "Ingredients" span.sub { " for " (n) " " (servings_label(n)) } }
                        @if items.is_empty() {
                            p.muted { "No ingredients." }
                        } @else {
                            ul.ing-list {
                                @for i in items {
                                    li {
                                        span.qty { span.mono { (fmt_qty(nutrition::scale(i.quantity, r.servings, n))) } " " span.unit { (i.unit) } }
                                        span.ing-name { (i.ingredient.name) @if !i.note.is_empty() { span.ing-note { ", " (i.note) } } }
                                    }
                                }
                            }
                        }
                    }
                    @if !r.steps.is_empty() {
                        section aria-labelledby="steps-h" {
                            h2 id="steps-h" { "Steps" }
                            ol.steps { @for s in &r.steps { li { span { @for p in step_pieces(s, items) { (step_piece(&p, r.servings, n)) } } } } }
                        }
                    }
                }
                aside.doc-side aria-label="Servings and nutrition" {
                    div.card.side-card {
                        form.scale method="get" action={"/recipes/" (id)} {
                            label for="servings" { "Servings" }
                            div.stepper {
                                @if n > 1 {
                                    a.step href={"/recipes/" (id) "?servings=" (n - 1)} aria-label="Fewer servings" { (icon("minus")) }
                                } @else {
                                    span.step.off aria-hidden="true" { (icon("minus")) }
                                }
                                input.mono id="servings" name="servings" type="number" inputmode="numeric" min="1" max="1000" step="1" value=(n);
                                a.step href={"/recipes/" (id) "?servings=" (n.saturating_add(1))} aria-label="More servings" { (icon("plus")) }
                            }
                            button.btn.sm.update type="submit" { "Update" }
                        }
                        h2.side-h { "Nutrition" }
                        @if let Some(sp) = split {
                            div.macro role="img" aria-label=(format!("Energy from protein {:.0}%, fat {:.0}%, carbs {:.0}%", sp[0], sp[1], sp[2])) {
                                span.mp style=(format!("width:{:.2}%", sp[0])) {}
                                span.mf style=(format!("width:{:.2}%", sp[1])) {}
                                span.mc style=(format!("width:{:.2}%", sp[2])) {}
                            }
                        }
                        table.nutri {
                            caption.sr { "Nutrition per serving and for all " (n) " " (servings_label(n)) }
                            thead {
                                tr {
                                    th scope="col" { span.sr { "Nutrient" } }
                                    th scope="col" { "Per serving" }
                                    th scope="col" { "Total" }
                                }
                            }
                            tbody {
                                @for (label, unit, per_serving, total, key) in stats {
                                    tr class={"s-" (key)} {
                                        th scope="row" { (label) " " span.unit { (unit) } }
                                        td.mono { (one(per_serving)) }
                                        td.mono { (one(total)) }
                                    }
                                }
                            }
                        }
                        @if !missing.is_empty() {
                            p.total.uncounted {
                                "Not counted: "
                                @for (k, ing) in missing.iter().enumerate() {
                                    @if k > 0 { ", " }
                                    a href={"/ingredients/" (ing.id) "/edit"} { (ing.name) }
                                }
                                " (no piece weight set)"
                            }
                        }
                        div.side-allergens {
                            h2.side-h { "Allergens" }
                            @if allergens.is_empty() { p.muted { "No known allergens" } } @else { (chips(allergens, None)) }
                        }
                    }
                }
            }
        }
    };
    layout(sh, page, body)
}

// ---------- ingredients ----------

fn ingredients_page() -> Page {
    let mut page = Page::new("Ingredients", Active::Ingredients);
    page.crumbs.push(("Ingredients".into(), None));
    page
}

pub fn ingredients(sh: &Shell, list: &[Ingredient], q: &str, error: Option<&str>) -> Html {
    let mut page = ingredients_page();
    let n = list.len() as i64;
    page.tools = html! {
        form.search-form method="get" action="/ingredients" role="search" data-live-filter {
            label.search {
                span.sr { "Search ingredients" }
                (icon("search"))
                input id="ing-q" type="search" name="q" value=(q) placeholder="Search ingredients" autocomplete="off";
                kbd { "/" }
            }
            button.sr type="submit" tabindex="-1" { "Search" }
        }
        a.btn.primary.new-btn href="/ingredients/new" { (icon("plus")) span { "New ingredient" } }
    };
    page.new_href = "/recipes/new".into();
    page.status = Some(
        html! { span id="ing-count" role="status" { (counted(n, "ingredient", "ingredients")) } },
    );
    let body = html! {
        header.pagehead {
            div.ph-title {
                span.ph-ico { (icon("carrot")) }
                div { h1 { "Ingredients" } p.muted { "Nutrition per 100 g" } }
            }
        }
        (alert(error))
        @if list.is_empty() {
            @if q.is_empty() {
                (empty_state("No ingredients yet", "Add ingredients with their nutrition, then use them in recipes.",
                    html! { a.btn.primary href="/ingredients/new" { (icon("plus")) span { "New ingredient" } } }))
            } @else {
                (empty_state(&format!("No ingredients match \u{201c}{q}\u{201d}"), "Try another search.",
                    html! { a.btn href="/ingredients" { "Show all ingredients" } }))
            }
        } @else {
            div.rows-wrap.ing-wrap {
                div.rows-head aria-hidden="true" {
                    span { "Name" }
                    span.r { "kcal" }
                    span.r { "Protein" }
                    span.r { "Fat" }
                    span.r { "Carbs" }
                    span { "Allergens" }
                    span {}
                }
                ul.rows id="ing-list" {
                    @for i in list {
                        li data-name=(i.name.to_lowercase()) {
                            div.row.ing {
                                span.c-name {
                                    span.ico { (icon("carrot")) }
                                    a.nm.stretch href={"/ingredients/" (i.id) "/edit"} { (i.name) }
                                    @if let Some(g) = i.grams_per_piece {
                                        span.pcw title="Weight of one piece" { (fmt_qty(g)) " g each" }
                                    }
                                }
                                span.c-num.mono data-label="kcal" { (fmt_qty(i.kcal)) }
                                span.c-num.mono data-label="protein" { (fmt_qty(i.protein)) span.u { " g" } }
                                span.c-num.mono data-label="fat" { (fmt_qty(i.fat)) span.u { " g" } }
                                span.c-num.mono data-label="carbs" { (fmt_qty(i.carbs)) span.u { " g" } }
                                span.c-all { (chips(&i.allergens, Some(3))) }
                                span.c-actions {
                                    a.btn.ghost.icon.sm href={"/ingredients/" (i.id) "/edit"} aria-label=(format!("Edit {}", i.name)) title="Edit" { (icon("pencil")) }
                                    form.inline method="post" action={"/ingredients/" (i.id) "/delete"}
                                        data-confirm=(format!("Delete \u{201c}{}\u{201d}? This cannot be undone.", i.name)) data-confirm-label="Delete ingredient" {
                                        button.btn.ghost.danger.icon.sm type="submit" aria-label=(format!("Delete {}", i.name)) title="Delete" { (icon("trash")) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        div.empty id="no-match" hidden {
            (art("folder"))
            h2 { "No ingredients match \u{201c}" span id="no-match-q" {} "\u{201d}" }
            p.muted { "Check the spelling or try a shorter word." }
        }
    };
    layout(sh, page, body)
}

pub fn ingredient_form(
    sh: &Shell,
    action: &str,
    heading: &str,
    f: &IngredientForm,
    error: Option<&str>,
) -> Html {
    let mut page = ingredients_page();
    page.crumbs = vec![
        ("Ingredients".into(), Some("/ingredients".into())),
        (heading.into(), None),
    ];
    let body = html! {
        h1.page-title { (heading) }
        (alert(error))
        form.form-grid method="post" action=(action) {
            div.fg-a {
                section.card {
                    div.field {
                        label for="name" { "Name" }
                        input id="name" name="name" required maxlength="200" autocomplete="off" value=(f.name);
                    }
                }
                section.card.finder aria-labelledby="finder-title" {
                    div.card-head {
                        h2 id="finder-title" { (icon("search")) "Find nutrition data" }
                    }
                    p.muted.finder-help id="finder-help" {
                        "Type a food name to search the Ciqual database (about " (about_count(nutrition::food_count())) " foods, works offline), or a barcode (8\u{2013}14 digits) to look it up on Open Food Facts."
                    }
                    div.finder-bar {
                        label.search.big {
                            span.sr { "Find nutrition data by name or barcode" }
                            (icon("search"))
                            input id="finder-q" type="text" role="combobox" autocomplete="off" aria-autocomplete="none" aria-expanded="false"
                                aria-controls="finder-list" aria-describedby="finder-help" placeholder="Name or barcode" maxlength="100" value=(f.name);
                        }
                        button.btn id="finder-go" type="button" { "Search" }
                    }
                    p.finder-status.muted id="finder-status" aria-live="polite" {}
                    ul.hits id="finder-list" role="listbox" aria-label="Nutrition search results" hidden {}
                    p.filled id="finder-note" aria-live="polite" hidden {}
                }
            }
            div.fg-b {
                section.card aria-labelledby="nut-title" {
                    div.card-head {
                        h2 id="nut-title" { "Nutrition " span.sub { "per 100 g" } }
                    }
                    div.grid-2 {
                        (num_field("kcal", "Calories", "kcal", &f.kcal))
                        (num_field("protein", "Protein", "g", &f.protein))
                        (num_field("fat", "Fat", "g", &f.fat))
                        (num_field("carbs", "Carbs", "g", &f.carbs))
                    }
                }
                section.card aria-labelledby="piece-title" {
                    div.card-head {
                        h2 id="piece-title" { "Pieces" span.sub { "optional" } }
                    }
                    div.field {
                        label for="grams_per_piece" { "Weight of one piece" }
                        div.suffix-wrap.narrow {
                            input.mono id="grams_per_piece" name="grams_per_piece" type="number" inputmode="decimal" min="0" max="10000" step="any" aria-describedby="piece-hint" value=(f.grams_per_piece);
                            span.suffix aria-hidden="true" { "g" }
                        }
                        p.hint id="piece-hint" { "Used when a recipe counts this ingredient in pieces (pc), e.g. one egg \u{2248} 50 g." }
                    }
                }
                section.card aria-labelledby="all-title" {
                    div.card-head { h2 id="all-title" { "Allergens" } }
                    (allergen_toggles("allergens", &f.allergens))
                }
            }
            div.form-actions {
                button.btn.primary type="submit" { (icon("check")) span { "Save ingredient" } }
                a.btn href="/ingredients" { "Cancel" }
            }
        }
    };
    layout(sh, page, body)
}

// ---------- folders ----------

/// Create form (and the page a rejected create or rename comes back to).
pub fn folder_form(
    sh: &Shell,
    action: &str,
    heading: &str,
    name: &str,
    cancel: &str,
    error: Option<&str>,
) -> Html {
    let mut page = Page::new(heading, Active::All);
    page.exact = false;
    page.crumbs = vec![("Library".into(), Some("/".into())), (heading.into(), None)];
    let body = html! {
        h1.page-title { (heading) }
        (alert(error))
        form.stack method="post" action=(action) {
            section.card {
                div.field.measure {
                    label for="name" { "Folder name" }
                    input id="name" name="name" required maxlength="60" autocomplete="off" value=(name);
                    p.hint { "Up to 60 characters. Names are not case sensitive, so \u{201c}Baking\u{201d} and \u{201c}baking\u{201d} are the same folder." }
                }
            }
            div.form-actions {
                button.btn.primary type="submit" { (icon("check")) span { "Save folder" } }
                a.btn href=(cancel) { "Cancel" }
            }
        }
    };
    layout(sh, page, body)
}

// ---------- shopping list ----------

fn shop_item(i: &ShopItem) -> Html {
    let amount = match (i.quantity, i.unit.as_deref()) {
        (Some(q), Some(u)) => Some(shopping::show(q, u)),
        _ => None,
    };
    let (check_to, check_label) = if i.checked {
        ("0", format!("Put {} back on the list", i.name))
    } else {
        ("1", format!("Mark {} as bought", i.name))
    };
    html! {
        li.shop-item data-id=(i.id) data-pos=(i.position) data-checked=(if i.checked { "1" } else { "0" }) {
            form.shop-check method="post" action={"/shopping/" (i.id) "/check"} {
                input type="hidden" name="checked" value=(check_to);
                button.chk type="submit" role="checkbox" aria-checked=(if i.checked { "true" } else { "false" }) aria-label=(check_label) title=(check_label) { (icon("check")) }
            }
            @if let Some((q, u)) = &amount {
                span.shop-qty.mono { (q) " " span.u { (u) } }
            }
            span class={"shop-name" @if amount.is_none() { " wide" }} { (i.name) }
            form.inline.shop-remove method="post" action={"/shopping/" (i.id) "/delete"} {
                button.btn.ghost.icon.sm type="submit" aria-label=(format!("Remove {} from the list", i.name)) title="Remove" { (icon("x")) }
            }
        }
    }
}

pub fn shopping_list(sh: &Shell, items: &[ShopItem], error: Option<&str>, draft: &str) -> Html {
    let (open, done): (Vec<&ShopItem>, Vec<&ShopItem>) = items.iter().partition(|i| !i.checked);
    let mut page = Page::new("Shopping list", Active::Shopping);
    page.crumbs.push(("Library".into(), Some("/".into())));
    page.crumbs.push(("Shopping list".into(), None));
    page.tools = html! { (plain_search()) (new_recipe_button("/recipes/new")) };
    page.status = Some(html! {
        span role="status" { span data-shop-open { (counted(open.len() as i64, "item", "items")) } " to buy"
        " \u{b7} " span data-shop-done { (counted(done.len() as i64, "item", "items")) } " checked" }
    });
    let body = html! {
        header.pagehead {
            div.ph-title {
                span.ph-ico { (icon("shopping-cart")) }
                div {
                    h1 { "Shopping list" }
                    p.muted { "Check items off as you shop." }
                }
            }
            @if !items.is_empty() {
                div.ph-actions {
                    button.btn.ghost.js-only type="button" data-copy { (icon("copy")) span { "Copy" } }
                    button.btn.ghost.js-only type="button" data-print { (icon("printer")) span { "Print" } }
                }
            }
        }
        (alert(error))
        form.shop-add method="post" action="/shopping" id="add" {
            label.sr for="shop-name" { "Add an item" }
            input id="shop-name" name="name" required maxlength="200" autocomplete="off" placeholder="Add an item\u{2026}" value=(draft);
            button.btn.primary type="submit" { (icon("plus")) span { "Add" } }
        }
        @if items.is_empty() {
            (empty_state("Your shopping list is empty", "Add the ingredients of a recipe from its page, or type an item above.",
                html! { a.btn href="/" { "Browse recipes" } }))
        } @else {
            section.shop-group aria-labelledby="shop-open-h" {
                div.group-head { h2 id="shop-open-h" { "To buy " span.sub { "(" span data-shop-open-n { (open.len()) } ")" } } }
                ul.shop-list id="shop-open" { @for i in &open { (shop_item(i)) } }
                p.muted.shop-none id="shop-none" hidden[!open.is_empty()] { "Nothing left to buy." }
            }
            section.shop-group id="shop-done-group" aria-labelledby="shop-done-h" hidden[done.is_empty()] {
                div.group-head {
                    h2 id="shop-done-h" { "Checked " span.sub { "(" span data-shop-done-n { (done.len()) } ")" } }
                    (action_form("/shopping/clear-checked", "ghost sm", "x", "Clear checked", false, None))
                }
                ul.shop-list.done id="shop-done" { @for i in &done { (shop_item(i)) } }
            }
            div.shop-foot {
                (action_form(
                    "/shopping/clear-all", "ghost danger sm", "trash", "Clear all", false,
                    Some(("Clear the whole shopping list? Every item is removed, checked or not.", "Clear list")),
                ))
            }
        }
    };
    layout(sh, page, body)
}

// ---------- settings ----------

fn seg_radios(name: &str, options: &[(&str, &str)], current: &str, with_icons: bool) -> Html {
    html! {
        div.seg.radios role="radiogroup" aria-labelledby={"lbl-" (name)} {
            @for (key, label) in options {
                label.seg-item {
                    input type="radio" name=(name) value=(key) checked[*key == current];
                    span {
                        @if with_icons {
                            (icon(match *key { "light" => "sun", "dark" => "moon", "system" => "monitor", "grid" => "grid", _ => "list" }))
                        }
                        (label)
                    }
                }
            }
        }
    }
}

fn setting_row(id: &str, title: &str, desc: &str, control: Html) -> Html {
    html! {
        div.setting {
            div.setting-text { h3 id={"lbl-" (id)} { (title) } p.muted { (desc) } }
            div.setting-ctl { (control) }
        }
    }
}

/// "about 2,600": the food count rounded to hundreds, with a thousands separator.
fn about_count(n: usize) -> String {
    let n = (n + 50) / 100 * 100;
    if n >= 1000 { format!("{},{:03}", n / 1000, n % 1000) } else { n.to_string() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    Account,
    People,
}

/// A message on the settings page, shown in its section. `draft` refills the username of "Add a person".
pub struct SettingsNotice<'a> {
    pub section: Section,
    pub error: bool,
    pub text: &'a str,
    pub draft: String,
}

/// The settings page. `people` is everyone (only filled for an admin, who sees the People section).
pub fn settings(sh: &Shell, people: &[crate::auth::Account], msg: Option<&SettingsNotice>) -> Html {
    let mut page = Page::new("Settings", Active::Settings);
    page.crumbs.push(("Settings".into(), None));
    let pf = &sh.prefs;
    let me = sh.user.as_ref();
    let admin = me.is_some_and(|u| u.admin);
    let note = |section: Section| html! {
        @if let Some(m) = msg.filter(|m| m.section == section) { (notice(if m.error { "error" } else { "success" }, m.text)) }
    };
    let draft = msg.filter(|m| m.section == Section::People).map_or("", |m| m.draft.as_str());
    let body = html! {
        header.pagehead {
            div.ph-title { span.ph-ico { (icon("settings")) } div { h1 { "Settings" } p.muted { "Appearance is saved for you. Everything else is shared by everyone who signs in." } } }
        }
        div.settings {
            nav.settings-nav aria-label="Settings sections" {
                a href="#appearance" { (icon("palette")) "Appearance" }
                a href="#account" { (icon("user")) "Account" }
                @if admin { a href="#people" { (icon("users")) "People" } }
                @if admin { a href="#data" { (icon("hard-drive")) "Data" } }
                a href="#nutrition-data" { (icon("database")) "Nutrition data" }
                a href="#about" { (icon("info")) "About" }
            }
            div.settings-main {
                section.card id="appearance" aria-labelledby="appearance-h" {
                    h2 id="appearance-h" { "Appearance" }
                    form method="post" action="/settings/appearance" data-appearance {
                        input type="hidden" name="back" value="/settings#appearance";
                        (setting_row("theme", "Theme", "Follow your device, or always use light or dark.", seg_radios("theme", &prefs::THEMES, pf.theme, true)))
                        (setting_row("text_size", "Text size", "Scales the whole interface.", html! {
                            (seg_radios("text_size", &prefs::SIZES, pf.size, false))
                            p.preview { "2 eggs, 120 g flour, a pinch of salt: " span.mono { "420" } " kcal per serving." }
                        }))
                        (setting_row("density", "Density", "Row height and spacing in lists.", seg_radios("density", &prefs::DENSITIES, pf.density, false)))
                        (setting_row("view", "Default recipe view", "How recipes are listed unless a page says otherwise.", seg_radios("view", &prefs::VIEWS, pf.view, true)))
                        (setting_row("reduce_motion", "Reduce motion", "Turns off animations. FoodPal also follows your system setting.", html! {
                            label.switch {
                                input type="hidden" name="reduce_motion" value="0";
                                input type="checkbox" role="switch" name="reduce_motion" value="1" checked[pf.reduce_motion];
                                span.track aria-hidden="true" {}
                                span.sr { "Reduce motion" }
                            }
                        }))
                        div.setting-save.no-js-only { button.btn.primary type="submit" { "Save appearance" } }
                    }
                }
                @if let Some(me) = me {
                    section.card id="account" aria-labelledby="account-h" {
                        h2 id="account-h" { "Account" }
                        p.muted { "Signed in as " strong { (me.username) } @if me.admin { " (admin)" } "." }
                        (note(Section::Account))
                        form.account-form method="post" action="/settings/password" {
                            h3 { "Change your password" }
                            // For password managers: which account this password belongs to.
                            input type="hidden" name="username" autocomplete="username" value=(me.username);
                            div.field {
                                label for="current" { "Current password" }
                                input id="current" name="current" type="password" required maxlength=(crate::auth::PASSWORD_MAX) autocomplete="current-password";
                            }
                            div.grid-2 {
                                div.field {
                                    label for="new-password" { "New password" }
                                    input id="new-password" name="password" type="password" required minlength=(crate::auth::PASSWORD_MIN)
                                        maxlength=(crate::auth::PASSWORD_MAX) autocomplete="new-password" aria-describedby="new-password-help";
                                    p.hint id="new-password-help" { "At least 8 characters. Your other devices are signed out." }
                                }
                                div.field {
                                    label for="confirm-password" { "Repeat new password" }
                                    input id="confirm-password" name="confirm" type="password" required minlength=(crate::auth::PASSWORD_MIN)
                                        maxlength=(crate::auth::PASSWORD_MAX) autocomplete="new-password";
                                }
                            }
                            div.form-actions { button.btn.primary type="submit" { (icon("key-round")) span { "Change password" } } }
                        }
                    }
                }
                @if let Some(me) = me.filter(|u| u.admin) {
                    section.card id="people" aria-labelledby="people-h" {
                        h2 id="people-h" { "People" }
                        p.muted { "Everyone here signs in with their own username and password and shares the same recipes, folders, ingredients and shopping list. Admins can also add and remove people and download backups." }
                        (note(Section::People))
                        ul.people aria-label="People who can sign in" {
                            @for p in people {
                                li.setting {
                                    div.setting-text {
                                        h3.person-name {
                                            (icon("user")) span { (p.username) }
                                            @if p.admin { span.chip { "Admin" } }
                                            @if p.id == me.id { span.chip.more { "You" } }
                                        }
                                    }
                                    @if p.id != me.id {
                                        div.setting-ctl.person-actions {
                                            details.menu {
                                                summary.btn.sm { (icon("key-round")) span { "Set password" } }
                                                div.menu-panel {
                                                    form method="post" action=(format!("/settings/people/{}/password", p.id)) {
                                                        p.menu-title { "New password for " (p.username) }
                                                        div.field {
                                                            label for=(format!("pw-{}", p.id)) { "Password" }
                                                            input.mono id=(format!("pw-{}", p.id)) name="password" type="text" required
                                                                minlength=(crate::auth::PASSWORD_MIN) maxlength=(crate::auth::PASSWORD_MAX)
                                                                autocomplete="off" autocapitalize="none" spellcheck="false";
                                                            p.hint { "Give it to them. They are signed out everywhere." }
                                                        }
                                                        div.form-actions { button.btn.primary.sm type="submit" { "Set password" } }
                                                    }
                                                }
                                            }
                                            (action_form(
                                                &format!("/settings/people/{}/delete", p.id), "ghost danger sm", "trash", "Remove", false,
                                                Some((&format!("Remove \u{201c}{}\u{201d}? They can no longer sign in. Recipes stay.", p.username), "Remove")),
                                            ))
                                        }
                                    }
                                }
                            }
                        }
                        form.add-person method="post" action="/settings/people" {
                            h3 { "Add a person" }
                            div.grid-2 {
                                div.field {
                                    label for="person-username" { "Username" }
                                    input id="person-username" name="username" required maxlength=(crate::auth::USERNAME_MAX) pattern="[A-Za-z0-9._\\-]+"
                                        value=(draft) autocomplete="off" autocapitalize="none" spellcheck="false" aria-describedby="person-username-help";
                                    p.hint id="person-username-help" { "Letters, digits, dots, dashes or underscores." }
                                }
                                div.field {
                                    label for="person-password" { "Password" }
                                    input.mono id="person-password" name="password" type="text" required minlength=(crate::auth::PASSWORD_MIN)
                                        maxlength=(crate::auth::PASSWORD_MAX) autocomplete="off" autocapitalize="none" spellcheck="false"
                                        aria-describedby="person-password-help";
                                    p.hint id="person-password-help" { "At least 8 characters. Give it to them; they can change it." }
                                }
                            }
                            div.switch-row {
                                label.switch {
                                    input id="person-admin" type="checkbox" role="switch" name="admin" value="1";
                                    span.track aria-hidden="true" {}
                                }
                                label for="person-admin" { "Admin" span.hint { " \u{b7} can add and remove people and download backups" } }
                            }
                            div.form-actions { button.btn.primary type="submit" { (icon("user-plus")) span { "Add person" } } }
                        }
                    }
                }
                @if admin {
                section.card id="data" aria-labelledby="data-h" {
                    h2 id="data-h" { "Data" }
                    p.muted { "Recipes, ingredients, photos, the shopping list and these settings live in one database file on the server." }
                    (setting_row("backup", "Backup", "Download a consistent copy of everything as one file.", html! {
                        a.btn href="/settings/backup" { (icon("download")) span { "Download backup" } }
                    }))
                    div.restore {
                        h3 { "Restore a backup" }
                        ol {
                            li { "Stop FoodPal." }
                            li { "Replace the database file with the backup. It is the file named by " code { "FOODPAL_DB" } ", by default " code { "~/.local/share/foodpal/foodpal.db" } " (under " code { "XDG_DATA_HOME" } " if that is set). The line FoodPal prints when it starts shows the full path. With Docker it is " code { "data/foodpal.db" } " next to " code { "docker-compose.yml" } "." }
                            li { "Start FoodPal again." }
                        }
                    }
                }
                }
                section.card id="nutrition-data" aria-labelledby="nutrition-data-h" {
                    h2 id="nutrition-data-h" { "Nutrition data" }
                    p.muted { "Where the values in the ingredient form come from. Nothing to set up." }
                    dl.about {
                        div {
                            dt { "Food names" }
                            dd {
                                a href=(FOOD_DATA_URL) rel="noopener" target="_blank" { "Ciqual 2025, ANSES" } " (French food safety agency)"
                                " \u{b7} " "about " (about_count(nutrition::food_count())) " foods, searched offline"
                                " \u{b7} " "data version " span.mono { (nutrition::food_data_version()) }
                            }
                        }
                        div {
                            dt { "Barcodes" }
                            dd {
                                a href=(OFF_URL) rel="noopener" target="_blank" { "Open Food Facts" } " (needs internet)"
                                " \u{b7} " a href=(ODBL_URL) rel="noopener" target="_blank" { "ODbL" }
                            }
                        }
                    }
                }
                section.card id="about" aria-labelledby="about-h" {
                    h2 id="about-h" { "About" }
                    dl.about {
                        div { dt { "Version" } dd.mono { (env!("CARGO_PKG_VERSION")) } }
                        div {
                            dt { "Food data" }
                            dd {
                                "Source: Anses, "
                                a href=(FOOD_DATA_URL) rel="noopener" target="_blank" { "Ciqual French food composition table 2025" }
                                ". Barcodes: "
                                a href=(OFF_URL) rel="noopener" target="_blank" { "Open Food Facts" }
                                ", "
                                a href=(ODBL_URL) rel="noopener" target="_blank" { "ODbL" }
                                "."
                            }
                        }
                        div { dt { "Allergens" } dd { "Allergen data is entered by you or comes from Open Food Facts and can be incomplete. Always check the product label." } }
                    }
                }
            }
        }
    };
    layout(sh, page, body)
}

const FOOD_DATA_URL: &str = "https://ciqual.anses.fr/";
const OFF_URL: &str = "https://world.openfoodfacts.org/";
const ODBL_URL: &str = "https://opendatacommons.org/licenses/odbl/1-0/";

// ---------- errors ----------

pub fn error_page(sh: &Shell, title: &str, message: &str) -> Html {
    let mut page = Page::new(title, Active::None);
    page.crumbs.push((title.into(), None));
    let body = html! {
        (empty_state(title, message, html! { a.btn.primary href="/" { "Back to recipes" } }))
    };
    layout(sh, page, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh() -> Shell {
        Shell {
            prefs: Appearance::default(),
            folders: vec![Folder {
                id: 1,
                name: "<b>Bread</b>".into(),
                count: 1,
            }],
            counts: Counts {
                all: 1,
                favorites: 0,
                unfiled: 0,
                shopping: 2,
            },
            back: "/".into(),
            user: None,
        }
    }

    const EVIL: &str = "<script>alert(1)</script>\"'&";

    fn ing(name: &str) -> Ingredient {
        Ingredient {
            id: 7,
            name: name.into(),
            kcal: 1.0,
            protein: 1.0,
            fat: 1.0,
            carbs: 1.0,
            allergens: vec!["milk"],
            grams_per_piece: Some(50.0),
        }
    }

    fn assert_escaped(page: Html, what: &str) {
        let s = page.into_string();
        assert!(
            !s.contains("<script>alert(1)"),
            "{what}: raw script tag in output"
        );
        assert!(
            s.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "{what}: user text missing or not escaped"
        );
    }

    #[test]
    fn user_data_is_escaped_everywhere() {
        let sh = sh();
        let recipe = Recipe {
            id: 1,
            title: EVIL.into(),
            servings: 2,
            steps: vec![format!("{EVIL}\nsecond"), EVIL.into()],
            favorite: true,
            folder_id: Some(1),
            description: format!("{EVIL}\nsecond line"),
            prep_minutes: Some(5),
            cook_minutes: None,
            source_url: "https://example.com/a?b=\"><script>alert(1)</script>".into(),
            photo_version: Some(3),
        };
        let item = Item {
            ingredient: ing(EVIL),
            quantity: 1.0,
            unit: "g".into(),
            note: EVIL.into(),
        };
        assert_escaped(recipe_view(&sh, &recipe, &item), "recipe");
        let card = Card {
            recipe: recipe.clone(),
            kcal: 10.0,
            allergens: vec!["milk"],
        };
        let q = ListQuery {
            q: EVIL.into(),
            ..Default::default()
        };
        assert_escaped(
            index(&sh, &q, std::slice::from_ref(&card)),
            "list in search",
        );
        assert_escaped(
            index(
                &sh,
                &ListQuery {
                    view: Some("grid"),
                    ..q.clone()
                },
                std::slice::from_ref(&card),
            ),
            "grid",
        );
        assert_escaped(
            ingredients(&sh, &[ing(EVIL)], EVIL, Some(EVIL)),
            "ingredients",
        );
        let form = RecipeForm {
            title: EVIL.into(),
            steps: vec![EVIL.into(), format!("{{{EVIL}}}")],
            description: EVIL.into(),
            source_url: EVIL.into(),
            rows: vec![RowForm {
                ingredient_id: "7".into(),
                quantity: EVIL.into(),
                unit: "g".into(),
                note: EVIL.into(),
            }],
            ..RecipeForm::blank(None)
        };
        assert_escaped(
            recipe_form(
                &sh,
                "/recipes",
                "New recipe",
                &form,
                &[ing(EVIL)],
                Some(EVIL),
                None,
            ),
            "recipe form",
        );
        let iform = IngredientForm {
            name: EVIL.into(),
            grams_per_piece: EVIL.into(),
            ..IngredientForm::blank()
        };
        assert_escaped(
            ingredient_form(&sh, "/ingredients", "New ingredient", &iform, Some(EVIL)),
            "ingredient form",
        );
        assert_escaped(
            folder_form(&sh, "/folders", "New folder", EVIL, "/", Some(EVIL)),
            "folder form",
        );
        assert_escaped(error_page(&sh, "Oops", EVIL), "error page");
        let in_folder = ListQuery {
            scope: Scope::Folder(1),
            ..Default::default()
        };
        let s = index(&sh, &in_folder, &[]).into_string();
        assert!(
            s.contains("&lt;b&gt;Bread&lt;/b&gt;") && !s.contains("<b>Bread"),
            "folder name escaped"
        );
    }

    fn recipe_view(sh: &Shell, r: &Recipe, item: &Item) -> Html {
        recipe(sh, r, std::slice::from_ref(item), 2, &["milk"], None)
    }

    #[test]
    fn ingredient_json_cannot_close_the_script_tag() {
        let s = recipe_form(
            &sh(),
            "/recipes",
            "New recipe",
            &RecipeForm::blank(None),
            &[ing("</script><img src=x onerror=alert(1)>")],
            None,
            None,
        )
        .into_string();
        let start =
            s.find(r#"id="ingredients-data">"#).unwrap() + r#"id="ingredients-data">"#.len();
        let json = &s[start..start + s[start..].find("</script>").unwrap()];
        assert!(!json.contains('<'), "{json}");
        // It is still valid JSON that decodes to the original name.
        let v: Value = serde_json::from_str(json).unwrap();
        assert_eq!(
            v["ingredients"][0]["name"],
            "</script><img src=x onerror=alert(1)>"
        );
        assert_eq!(v["ingredients"][0]["allergens"][0], "milk");
        assert_eq!(v["allergens"].as_array().unwrap().len(), 14);
    }

    #[test]
    fn list_query_round_trips_to_a_url() {
        let q = ListQuery {
            scope: Scope::Folder(3),
            q: "a b&c".into(),
            free_of: vec!["gluten", "milk"],
            view: Some("grid"),
        };
        assert_eq!(
            q.href(),
            "/?folder=3&q=a%20b%26c&free_of=gluten&free_of=milk&view=grid"
        );
        assert_eq!(ListQuery::default().href(), "/");
        assert_eq!(
            ListQuery {
                scope: Scope::Favorites,
                ..Default::default()
            }
            .href(),
            "/?fav=1"
        );
        assert_eq!(
            ListQuery {
                scope: Scope::Unfiled,
                ..Default::default()
            }
            .href(),
            "/?folder=unfiled"
        );
        assert_eq!(urlenc("\u{e9}/"), "%C3%A9%2F");
    }

    #[test]
    fn only_the_current_sidebar_entry_is_marked() {
        let s = index(
            &sh(),
            &ListQuery {
                scope: Scope::Favorites,
                ..Default::default()
            },
            &[],
        )
        .into_string();
        assert_eq!(
            s.matches("aria-current=\"page\"").count(),
            2,
            "sidebar entry and breadcrumb"
        );
        assert!(s.contains(r#"href="/?fav=1" aria-current="page""#));
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(minutes_label(0), "0 min");
        assert_eq!(minutes_label(45), "45 min");
        assert_eq!(minutes_label(60), "1 h");
        assert_eq!(minutes_label(75), "1 h 15 min");
        assert_eq!(minutes_label(1440), "24 h");
        let label = |p, c| {
            time_parts(p, c)
                .into_iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(" / ")
        };
        assert_eq!(label(Some(15), Some(30)), "Prep 15 min / Cook 30 min / Total 45 min");
        assert_eq!(label(Some(15), None), "Prep 15 min", "no total from one part");
        assert_eq!(label(None, Some(75)), "Cook 1 h 15 min");
        assert_eq!(label(Some(0), Some(0)), "", "zero minutes are not shown");
        assert_eq!(label(None, None), "");
    }

    #[test]
    fn source_hosts_are_only_taken_from_web_addresses() {
        let h = |u| url_host(u);
        assert_eq!(h("https://www.Example.com/a/b?c=d#e").as_deref(), Some("www.example.com"));
        assert_eq!(h("http://example.org").as_deref(), Some("example.org"));
        assert_eq!(h("HTTPS://example.org:8443/x").as_deref(), Some("example.org"));
        assert_eq!(h("https://user:pw@example.org/x").as_deref(), Some("example.org"));
        assert_eq!(h("https://[::1]:8080/x").as_deref(), Some("::1"));
        assert_eq!(h("https://bücher.example/x").as_deref(), Some("xn--bcher-kva.example"), "shown as the browser goes");
        assert_eq!(h("https://\u{430}pple.com/").as_deref(), Some("xn--pple-43d.com"), "a Cyrillic a is not apple.com");
        for bad in [
            "javascript:alert(1)",
            "data:text/html,hi",
            "ftp://example.com",
            "example.com",
            "//example.com",
            "https://",
            "https:///path",
            "https://exa mple.com",
            "https://example.com/a b",
            "https://exa\nmple.com",
            "https://<script>.com",
            "https://evil.example\\@trusted.example/login",
            "https://evil.example\\.trusted.example",
        ] {
            assert_eq!(h(bad), None, "{bad:?}");
        }
    }

    fn shop(id: i64, name: &str, qty: Option<(f64, &str)>, checked: bool) -> ShopItem {
        ShopItem {
            id,
            ingredient_id: qty.map(|_| id),
            name: name.into(),
            quantity: qty.map(|q| q.0),
            unit: qty.map(|q| q.1.into()),
            checked,
            position: id,
        }
    }

    #[test]
    fn shopping_list_groups_open_and_checked_items() {
        let items = [
            shop(1, "Flour", Some((1500.0, "g")), false),
            shop(2, "Paper towels", None, false),
            shop(3, "Milk", Some((2.0, "l")), true),
        ];
        let s = shopping_list(&sh(), &items, None, "").into_string();
        assert!(s.contains("1.5") && s.contains(">kg<"), "1500 g is shown as 1.5 kg: {s}");
        assert!(s.contains(r#"action="/shopping/1/check""#) && s.contains(r#"action="/shopping/3/check""#));
        assert!(s.contains(r#"name="checked" value="1""#), "an open item is checked by posting 1");
        assert!(s.contains(r#"name="checked" value="0""#), "a checked item is unchecked by posting 0");
        assert!(s.contains("shop-name wide"), "an item without an amount uses the amount's room");
        let (open, rest) = s.split_once(r#"id="shop-done""#).expect("checked group");
        assert!(open.contains("Flour") && open.contains("Paper towels") && !open.contains("Milk"));
        assert!(rest.contains("Milk") && !rest.contains("Flour"));
        assert!(s.contains("data-confirm"), "Clear all asks first");
        assert!(s.contains(r#"action="/shopping/clear-checked""#) && s.contains(r#"action="/shopping/clear-all""#));
        assert!(s.contains(r#"maxlength="200""#), "the custom item field has the same limit as the server");
    }

    #[test]
    fn empty_shopping_list_explains_itself_and_keeps_the_draft() {
        let s = shopping_list(&sh(), &[], Some("Enter what you need to buy."), "<b>x</b>").into_string();
        assert!(s.contains("Enter what you need to buy."));
        assert!(s.contains("value=\"&lt;b&gt;x&lt;/b&gt;\""), "the draft comes back, escaped");
        assert!(!s.contains("Clear all"), "nothing to clear");
        assert!(s.contains("add") || s.contains("Add"), "tells how to fill the list");
    }

    #[test]
    fn login_page_has_no_sidebar_and_escapes_next() {
        let s = login(&Appearance::default(), Some("Wrong password"), "<b>ann</b>", "/a?b=\"><script>alert(1)</script>").into_string();
        assert!(s.contains("Wrong password"));
        assert!(s.contains(r#"type="password""#) && s.contains(r#"action="/login""#));
        assert!(!s.contains("<script>alert(1)"), "next is escaped");
        assert!(!s.contains("sidebar") && !s.contains("/settings"), "nothing to navigate to before signing in");
        assert!(s.contains(r#"href="/forgot-password""#));
    }

    #[test]
    fn forgot_password_page_tells_who_sets_a_new_one() {
        let s = forgot_password(&Appearance::default()).into_string();
        assert!(s.contains("Settings › People") && s.contains("reset-password yourname"));
        assert!(s.contains(r#"href="/login""#) && !s.contains("sidebar") && !s.contains("<form"));
    }

    #[test]
    fn pieces_without_a_weight_are_named_in_the_recipe() {
        let r = Recipe {
            id: 1,
            title: "Omelette".into(),
            servings: 2,
            steps: vec!["Whisk".into()],
            favorite: false,
            folder_id: None,
            description: String::new(),
            prep_minutes: None,
            cook_minutes: None,
            source_url: String::new(),
            photo_version: None,
        };
        let mut egg = ing("Eggs");
        egg.grams_per_piece = None;
        let item = Item { ingredient: egg, quantity: 3.0, unit: "pc".into(), note: String::new() };
        let s = recipe(&sh(), &r, &[item], 2, &[], None).into_string();
        assert!(s.contains("Not counted"), "{s}");
        assert!(s.contains("no piece weight set"));
        assert!(s.contains(r#"href="/ingredients/7/edit""#), "the name links to the ingredient to fix it");
        assert!(s.contains("Add photo") && !s.contains(r#"class="hero""#), "no photo: an add button, no hero");
        // with a weight set the note is gone
        let mut egg = ing("Eggs");
        egg.grams_per_piece = Some(50.0);
        let item = Item { ingredient: egg, quantity: 3.0, unit: "pc".into(), note: "beaten".into() };
        let s = recipe(&sh(), &r, &[item], 2, &[], None).into_string();
        assert!(!s.contains("Not counted"));
        assert!(s.contains(", beaten"), "the ingredient's note follows its name");
        // the ingredient list shows the piece weight, and only where there is one
        let mut plain = ing("Rice");
        plain.id = 8;
        plain.grams_per_piece = None;
        let s = ingredients(&sh(), &[ing("Eggs"), plain], "", None).into_string();
        assert_eq!(s.matches("g each").count(), 1);
        assert!(s.contains("50 g each"));
    }

    /// The two number cells (per serving, total) of each nutrition row, in the order Calories, Protein, Fat, Carbs.
    fn nutrition_cells(page: &str) -> Vec<[String; 2]> {
        ["k", "p", "f", "c"]
            .iter()
            .map(|key| {
                let row = page.split(&format!(r#"<tr class="s-{key}">"#)).nth(1).expect("row").split("</tr>").next().unwrap();
                let cells: Vec<String> = row.split(r#"<td class="mono">"#).skip(1).map(|c| c.split("</td>").next().unwrap().to_string()).collect();
                [cells[0].clone(), cells[1].clone()]
            })
            .collect()
    }

    #[test]
    fn nutrition_table_has_per_serving_and_total_columns() {
        let r = Recipe {
            id: 1,
            title: "Cake".into(),
            servings: 2,
            steps: Vec::new(),
            favorite: false,
            folder_id: None,
            description: String::new(),
            prep_minutes: None,
            cook_minutes: None,
            source_url: String::new(),
            photo_version: None,
        };
        // 200 g at 50 kcal, 10 g protein, 1 g fat and 20 g carbs per 100 g, in a recipe for 2 servings.
        let flour = Ingredient { kcal: 50.0, protein: 10.0, fat: 1.0, carbs: 20.0, ..ing("Flour") };
        let item = Item { ingredient: flour, quantity: 200.0, unit: "g".into(), note: String::new() };
        let page = |n| recipe(&sh(), &r, std::slice::from_ref(&item), n, &[], None).into_string();
        let cells = |n| nutrition_cells(&page(n));
        let table = |rows: [[&str; 2]; 4]| rows.map(|[a, b]| [a.to_string(), b.to_string()]).to_vec();

        // As written: 2 servings, so the total is twice the per-serving value.
        assert_eq!(cells(2), table([["50", "100"], ["10", "20"], ["1", "2"], ["20", "40"]]));
        // The total follows ?servings=; a serving stays the same size.
        assert_eq!(cells(5), table([["50", "250"], ["10", "50"], ["1", "5"], ["20", "100"]]));
        assert_eq!(cells(1), table([["50", "50"], ["10", "10"], ["1", "1"], ["20", "20"]]));

        let s = page(5);
        assert!(s.contains(r#"<th scope="col">Per serving</th>"#) && s.contains(r#"<th scope="col">Total</th>"#));
        for label in ["Calories", "Protein", "Fat", "Carbs"] {
            assert!(s.contains(&format!(r#"<th scope="row">{label} "#)), "{label}");
        }
        assert!(s.contains("Nutrition per serving and for all 5 servings"), "the table has a text name");
        assert!(!s.contains("Total for"), "the old sentence is gone");
        assert!(s.contains(r#"class="macro""#), "the macro bar stays");
    }

    #[test]
    fn a_photo_is_shown_with_its_version_in_the_address() {
        let mut r = Recipe {
            id: 4,
            title: "Soup".into(),
            servings: 2,
            steps: vec![],
            favorite: false,
            folder_id: None,
            description: String::new(),
            prep_minutes: Some(10),
            cook_minutes: Some(20),
            source_url: "https://www.example.com/soup".into(),
            photo_version: Some(1700000000),
        };
        let s = recipe(&sh(), &r, &[], 2, &[], None).into_string();
        assert!(s.contains(r#"src="/recipes/4/photo?v=1700000000""#));
        assert!(s.contains("Change photo") && s.contains("Remove photo"));
        assert!(s.contains("Total") && s.contains("30 min"));
        assert!(s.contains(r#"rel="noopener noreferrer nofollow""#) && s.contains(r#"target="_blank""#));
        assert!(s.contains("www.example.com"));
        r.source_url = "javascript:alert(1)".into();
        let s = recipe(&sh(), &r, &[], 2, &[], None).into_string();
        assert!(!s.contains("javascript:"), "a stored address that is not http(s) is never linked");
    }

    fn flour_item(name: &str, quantity: f64, unit: &str) -> Item {
        Item { ingredient: ing(name), quantity, unit: unit.into(), note: String::new() }
    }

    /// The text of one step as the recipe page renders it: `base` servings in the recipe, shown for `n`.
    fn step_html(body: &str, items: &[Item], base: i64, n: i64) -> String {
        html! { @for p in step_pieces(body, items) { (step_piece(&p, base, n)) } }.into_string()
    }

    #[test]
    fn step_links_show_the_amount_for_the_servings_on_screen() {
        let items = [flour_item("Flour", 200.0, "g"), flour_item("Eggs", 3.0, "pc")];
        let link = |name: &str, amount: &str| format!(r#"<span class="ing-ref">{name} <span class="ing-amt">{amount}</span></span>"#);
        assert_eq!(step_html("Mix {Flour} and {Eggs}.", &items, 2, 2), format!("Mix {} and {}.", link("Flour", "200 g"), link("Eggs", "3 pc")));
        assert_eq!(step_html("{Flour}", &items, 2, 3), link("Flour", "300 g"), "scaled up");
        assert_eq!(step_html("{Eggs}", &items, 2, 1), link("Eggs", "1.5 pc"), "scaled down, like the ingredient list");
    }

    #[test]
    fn step_links_match_ignoring_case_and_spaces() {
        let items = [flour_item("Free-range Eggs", 2.0, "pc")];
        for token in ["{free-range eggs}", "{FREE-RANGE EGGS}", "{  Free-range Eggs }"] {
            let s = step_html(token, &items, 1, 1);
            assert!(s.starts_with(r#"<span class="ing-ref">Free-range Eggs "#), "{token}: {s}");
        }
    }

    #[test]
    fn step_links_use_the_first_row_of_an_ingredient() {
        let items = [flour_item("Flour", 200.0, "g"), flour_item("Flour", 50.0, "g")];
        let s = step_html("{Flour}", &items, 1, 1);
        assert!(s.contains("200 g") && !s.contains("50 g"), "{s}");
    }

    #[test]
    fn step_tokens_that_link_nothing_stay_readable() {
        let items = [flour_item("Flour", 200.0, "g")];
        assert_eq!(step_html("Add {Sugar} now", &items, 1, 1), "Add Sugar now", "unknown: plain text, no braces");
        assert_eq!(step_html("Add {} now", &items, 1, 1), "Add  now");
        assert_eq!(step_html("Add {Flour and stir", &items, 1, 1), "Add {Flour and stir", "unclosed: literal");
        assert_eq!(step_html("a } b {x", &items, 1, 1), "a } b {x");
        assert_eq!(step_html("{Sugar} {Flour", &items, 1, 1), "Sugar {Flour");
        assert_eq!(step_html("no tokens\nsecond line", &items, 1, 1), "no tokens\nsecond line", "line breaks are kept for CSS");
        assert_eq!(step_html("", &items, 1, 1), "");
        assert_eq!(step_html("é{Sugar}ü{", &items, 1, 1), "éSugarü{", "multi-byte text around tokens");
    }

    #[test]
    fn step_text_is_escaped_inside_and_outside_braces() {
        let items = [flour_item("Flour", 200.0, "g"), flour_item(EVIL, 1.0, "g")];
        let s = step_html(&format!("{EVIL} {{Flour}} {{{EVIL}}} {{<script>alert(2)</script>}}"), &items, 1, 1);
        assert!(!s.contains("<script>"), "{s}");
        assert!(s.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(s.contains("&lt;script&gt;alert(2)&lt;/script&gt;"), "an unknown token is escaped too");
    }

    #[test]
    fn recipe_page_lists_the_steps_with_scaled_links() {
        let r = Recipe {
            id: 1,
            title: "Cake".into(),
            servings: 2,
            steps: vec!["Sift the {flour}.\nStir.".into(), "Bake. {Nothing}".into()],
            favorite: false,
            folder_id: None,
            description: String::new(),
            prep_minutes: None,
            cook_minutes: None,
            source_url: String::new(),
            photo_version: None,
        };
        let items = [flour_item("Flour", 200.0, "g")];
        let at = |n| recipe(&sh(), &r, &items, n, &[], None).into_string();
        let (two, six) = (at(2), at(6));
        assert!(two.contains(r#"<span class="ing-amt">200 g</span>"#) && six.contains(r#"<span class="ing-amt">600 g</span>"#));
        assert!(two.contains(r#"<ol class="steps">"#) && two.contains("Sift the <span"), "{two}");
        assert!(two.contains("Stir.") && two.contains("Bake. Nothing"));
        assert_eq!(two.matches("<li><span>").count(), 2, "a step is one list item");
        assert!(two.contains(r#"<span class="num">2</span> steps"#), "the status line counts the blocks");
        let none = Recipe { steps: vec![], ..r };
        assert!(!recipe(&sh(), &none, &items, 2, &[], None).into_string().contains(r#"class="steps""#));
    }

    #[test]
    fn step_editor_has_one_textarea_per_block_and_a_spare_without_script() {
        let form = |steps: &[&str]| RecipeForm { steps: steps.iter().map(|s| s.to_string()).collect(), ..RecipeForm::blank(None) };
        let page = |f: &RecipeForm| recipe_form(&sh(), "/recipes", "New recipe", f, &[ing("Flour")], None, None).into_string();
        let editor = |s: &str| -> String { s.split_once(r#"id="step-list""#).unwrap().1.split_once("</ol>").unwrap().0.to_string() };

        let s = editor(&page(&form(&["One\ntwo", "Three"])));
        assert_eq!(s.matches(r#"name="step""#).count(), 3, "two blocks and the spare: {s}");
        assert!(s.find("One\ntwo").unwrap() < s.find("Three").unwrap(), "in order");
        for n in 1..=3 {
            assert!(s.contains(&format!(r#"aria-label="Step {n}""#)), "step {n}");
        }
        assert_eq!(s.matches("data-spare").count(), 1);
        // A new recipe starts with one empty block; a block the user left empty last is not followed by another.
        assert_eq!(editor(&page(&form(&[]))).matches(r#"name="step""#).count(), 1);
        let s = editor(&page(&form(&["One", ""])));
        assert_eq!((s.matches(r#"name="step""#).count(), s.matches("data-spare").count()), (2, 0));
        // Reordering, deleting and dragging only exist with script.
        let s = page(&form(&["One"]));
        for needle in ["step-grip js-only", "step-tools js-only", "step-add js-only", "step-link js-only"] {
            assert!(s.contains(needle), "{needle}");
        }
        assert!(s.contains(r#"aria-label="Move up""#) && s.contains(r#"aria-label="Move down""#) && s.contains(r#"aria-label="Delete step""#));
        assert!(s.contains(r#"<template id="step-tpl">"#));
    }

    #[test]
    fn macro_split_uses_atwater_factors() {
        let [p, f, c] = macro_split(10.0, 10.0, 20.0).unwrap();
        assert!((p + f + c - 100.0).abs() < 1e-9);
        assert!((f - 90.0 / 210.0 * 100.0).abs() < 1e-9);
        assert!(macro_split(0.0, 0.0, 0.0).is_none());
    }
}
