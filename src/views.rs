//! HTML pages (maud). Styles live in `assets/style.css`, behavior in `assets/app.js`
//! and the icon sprite in `assets/sprite.svg`; all three are embedded in the binary.

use crate::db::{ALLERGENS, Counts, Folder, Ingredient, Item, Recipe, Scope};
use crate::nutrition::{self, UNITS, fmt_qty};
use crate::prefs::{self, Appearance};
use maud::{DOCTYPE, Html, html};
use serde_json::{Value, json};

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
    pub steps: String,
    /// A folder id, or empty for unfiled.
    pub folder_id: String,
    pub rows: Vec<RowForm>,
}

#[derive(Default)]
pub struct RowForm {
    pub ingredient_id: String,
    pub quantity: String,
    pub unit: String,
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
            rows: items
                .iter()
                .map(|i| RowForm {
                    ingredient_id: i.ingredient.id.to_string(),
                    quantity: i.quantity.to_string(),
                    unit: i.unit.clone(),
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
fn urlenc(s: &str) -> String {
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
}

impl Shell {
    pub fn plain() -> Shell {
        Shell {
            prefs: Appearance::default(),
            folders: Vec::new(),
            counts: Counts::default(),
            back: "/".into(),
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
    width: &'static str,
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
            width: "wide",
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

fn layout(sh: &Shell, p: Page, body: Html) -> Html {
    let pf = &sh.prefs;
    html! {
        (DOCTYPE)
        html lang="en" data-theme=(pf.theme) data-size=(pf.size) data-density=(pf.density) data-motion=(if pf.reduce_motion { "reduce" } else { "auto" }) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (p.title) " - FoodPal" }
                link rel="icon" href=(FAVICON);
                link rel="stylesheet" href="/assets/style.css";
                script src="/assets/app.js" {}
            }
            body {
                (SPRITE)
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
                        main id="main" class={"content " (p.width)} tabindex="-1" { (body) }
                        @if let Some(s) = &p.status { footer.statusbar { (s) } }
                    }
                }
            }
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
                span.sr { "Search recipes" }
                (icon("search"))
                input type="search" name="q" placeholder="Search recipes" autocomplete="off";
                kbd { "/" }
            }
            button.sr type="submit" tabindex="-1" { "Search" }
        }
    }
}

// ---------- recipe list ----------

fn recipe_row(sh: &Shell, c: &Card, folder_col: bool) -> Html {
    let r = &c.recipe;
    let folder = r.folder_id.and_then(|id| sh.folder(id));
    html! {
        li {
            a.row href={"/recipes/" (r.id)} {
                span.c-name {
                    span.ico { (icon("chef-hat")) }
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
                span.tile-ico { (icon("chef-hat")) @if r.favorite { span.fav role="img" aria-label="Favorite" { (icon_c("star", "fill")) } } }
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
                span.sr { "Search recipes" }
                (icon("search"))
                input type="search" name="q" value=(q.q) placeholder="Search recipes" autocomplete="off";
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
            (select_wrap(html! {
                select name="unit" aria-label="Unit" {
                    @for u in UNITS { option value=(u) selected[r.unit == u] { (u) } }
                }
            }))
            button.btn.ghost.icon.remove type="button" aria-label="Remove ingredient" title="Remove ingredient" { (icon("x")) }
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

pub fn recipe_form(
    sh: &Shell,
    action: &str,
    heading: &str,
    f: &RecipeForm,
    ings: &[Ingredient],
    error: Option<&str>,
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
    page.width = "form";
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
        form.stack.recipe-form method="post" action=(action) {
            section.card {
                div.field {
                    label for="title" { "Title" }
                    input id="title" name="title" required maxlength="200" value=(f.title);
                }
                div.grid-2 {
                    div.field {
                        label for="servings" { "Servings" }
                        input.mono id="servings" name="servings" type="number" inputmode="numeric" min="1" step="1" required value=(f.servings);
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
            section.card aria-labelledby="ing-title" {
                div.card-head {
                    h2 id="ing-title" { (icon("carrot")) "Ingredients" }
                }
                div id="rows" { @for r in &f.rows { (ing_row(r, ings)) } }
                button.btn.ghost id="add" type="button" { (icon("plus")) span { "Add ingredient" } }
            }
            section.card {
                div.field {
                    label for="steps" { "Steps" span.hint { " one per line" } }
                    textarea id="steps" name="steps" rows="8" { (f.steps) }
                }
            }
            div.form-actions {
                button.btn.primary type="submit" { (icon("check")) span { "Save recipe" } }
                a.btn href=(cancel) { "Cancel" }
            }
        }
        template id="row-tpl" { (ing_row(&RowForm::default(), ings)) }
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

/// `n` is the number of servings to display (quantities and totals are rescaled to it).
pub fn recipe(sh: &Shell, r: &Recipe, items: &[Item], n: i64, allergens: &[&str]) -> Html {
    let base = nutrition::totals(items);
    let whole = base.scaled(n as f64 / r.servings as f64);
    let per = base.scaled(1.0 / r.servings as f64);
    let id = r.id;
    let one = |v: f64| fmt_qty((v * 10.0).round() / 10.0);
    let folder = r.folder_id.and_then(|fid| sh.folder(fid));
    let split = macro_split(per.protein, per.fat, per.carbs);
    let steps: Vec<&str> = r.steps.lines().filter(|l| !l.trim().is_empty()).collect();

    let mut page = Page::new(
        &r.title,
        folder.map_or(Active::All, |f| Active::Folder(f.id)),
    );
    page.exact = false;
    page.width = "doc-width";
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
        " \u{b7} " (counted(steps.len() as i64, "step", "steps"))
    });

    let stats = [
        ("Calories", "kcal", per.kcal.round(), "k"),
        ("Protein", "g", per.protein, "p"),
        ("Fat", "g", per.fat, "f"),
        ("Carbs", "g", per.carbs, "c"),
    ];
    let move_options = html! {
        option value="" selected[r.folder_id.is_none()] { "Unfiled" }
        @for f in &sh.folders { option value=(f.id) selected[r.folder_id == Some(f.id)] { (f.name) } }
    };
    let body = html! {
        article.doc {
            header.doc-head {
                h1 { (r.title) @if r.favorite { span.fav role="img" aria-label="Favorite" { (icon_c("star", "fill")) } } }
                p.doc-meta {
                    span { span.mono { (r.servings) } " " (servings_label(r.servings)) }
                    span { span.mono { (fmt_qty(per.kcal.round())) } " kcal/serving" }
                    span { (icon("folder")) @if let Some(f) = folder { a href={"/?folder=" (f.id)} { (f.name) } } @else { "Unfiled" } }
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
                        h2 id="ingredients-h" { "Ingredients" }
                        @if items.is_empty() {
                            p.muted { "No ingredients." }
                        } @else {
                            ul.ing-list {
                                @for i in items {
                                    li {
                                        span.qty { span.mono { (fmt_qty(nutrition::scale(i.quantity, r.servings, n))) } " " span.unit { (i.unit) } }
                                        span.ing-name { (i.ingredient.name) }
                                    }
                                }
                            }
                        }
                    }
                    @if !steps.is_empty() {
                        section aria-labelledby="steps-h" {
                            h2 id="steps-h" { "Steps" }
                            ol.steps { @for s in &steps { li { span { (s) } } } }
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
                                input.mono id="servings" name="servings" type="number" inputmode="numeric" min="1" step="1" value=(n);
                                a.step href={"/recipes/" (id) "?servings=" (n.saturating_add(1))} aria-label="More servings" { (icon("plus")) }
                            }
                            button.btn.sm.update type="submit" { "Update" }
                        }
                        h2.side-h { "Nutrition " span.sub { "per serving" } }
                        @if let Some(sp) = split {
                            div.macro role="img" aria-label=(format!("Energy from protein {:.0}%, fat {:.0}%, carbs {:.0}%", sp[0], sp[1], sp[2])) {
                                span.mp style=(format!("width:{:.2}%", sp[0])) {}
                                span.mf style=(format!("width:{:.2}%", sp[1])) {}
                                span.mc style=(format!("width:{:.2}%", sp[2])) {}
                            }
                        }
                        dl.stats {
                            @for (label, unit, value, key) in stats {
                                div class={"stat s-" (key)} { dt { (label) } dd { span.mono { (one(value)) } " " span.unit { (unit) } } }
                            }
                        }
                        p.total {
                            "Total for " span.mono { (n) } " " (servings_label(n)) ": "
                            span.mono { (fmt_qty(whole.kcal.round())) } " kcal, "
                            span.mono { (one(whole.protein)) } " g protein, "
                            span.mono { (one(whole.fat)) } " g fat, "
                            span.mono { (one(whole.carbs)) } " g carbs"
                        }
                        @if base.skipped { p.total { "Some ingredients counted by piece are not included." } }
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
    page.width = "form";
    page.crumbs = vec![
        ("Ingredients".into(), Some("/ingredients".into())),
        (heading.into(), None),
    ];
    let body = html! {
        h1.page-title { (heading) }
        (alert(error))
        form.stack method="post" action=(action) {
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
                    "Type a food name to search the Swedish Food Agency database (about 2,600 foods, works offline), or a barcode (8\u{2013}14 digits) to look it up on Open Food Facts."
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
            section.card aria-labelledby="all-title" {
                div.card-head { h2 id="all-title" { "Allergens" } }
                (allergen_toggles("allergens", &f.allergens))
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
    page.width = "form";
    page.crumbs = vec![("Library".into(), Some("/".into())), (heading.into(), None)];
    let body = html! {
        h1.page-title { (heading) }
        (alert(error))
        form.stack method="post" action=(action) {
            section.card {
                div.field {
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

pub fn settings(sh: &Shell) -> Html {
    let mut page = Page::new("Settings", Active::Settings);
    page.crumbs.push(("Settings".into(), None));
    page.width = "settings-width";
    let pf = &sh.prefs;
    let body = html! {
        header.pagehead {
            div.ph-title { span.ph-ico { (icon("settings")) } div { h1 { "Settings" } p.muted { "Saved on this server and applied everywhere." } } }
        }
        div.settings {
            nav.settings-nav aria-label="Settings sections" {
                a href="#appearance" { (icon("palette")) "Appearance" }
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
                section.card id="nutrition-data" aria-labelledby="nutrition-data-h" {
                    h2 id="nutrition-data-h" { "Nutrition data" }
                    p.muted { "Where the values in the ingredient form come from. Nothing to set up." }
                    dl.about {
                        div {
                            dt { "Food names" }
                            dd {
                                a href=(FOOD_DATA_URL) rel="noopener" target="_blank" { "Livsmedelsverket" } " (Swedish Food Agency)"
                                " \u{b7} " "about " (about_count(nutrition::food_count())) " foods, searched offline"
                                " \u{b7} " "data version " span.mono { (nutrition::food_data_version()) }
                                " \u{b7} " a href=(CC_BY_URL) rel="noopener" target="_blank" { "CC\u{a0}BY\u{a0}4.0" }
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
                                "Food composition data: "
                                a href=(FOOD_DATA_URL) rel="noopener" target="_blank" { "Livsmedelsverket" }
                                " (Swedish Food Agency), "
                                a href=(CC_BY_URL) rel="noopener" target="_blank" { "CC\u{a0}BY\u{a0}4.0" }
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

const FOOD_DATA_URL: &str = "https://www.livsmedelsverket.se/en/about-us/open-data/food-composition-data/";
const CC_BY_URL: &str = "https://creativecommons.org/licenses/by/4.0/";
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
            },
            back: "/".into(),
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
            steps: format!("{EVIL}\nsecond"),
            favorite: true,
            folder_id: Some(1),
        };
        let item = Item {
            ingredient: ing(EVIL),
            quantity: 1.0,
            unit: "g".into(),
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
            steps: EVIL.into(),
            rows: vec![RowForm {
                ingredient_id: "7".into(),
                quantity: EVIL.into(),
                unit: "g".into(),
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
            ),
            "recipe form",
        );
        let iform = IngredientForm {
            name: EVIL.into(),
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
        recipe(sh, r, std::slice::from_ref(item), 2, &["milk"])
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
    fn macro_split_uses_atwater_factors() {
        let [p, f, c] = macro_split(10.0, 10.0, 20.0).unwrap();
        assert!((p + f + c - 100.0).abs() < 1e-9);
        assert!((f - 90.0 / 210.0 * 100.0).abs() < 1e-9);
        assert!(macro_split(0.0, 0.0, 0.0).is_none());
    }
}
