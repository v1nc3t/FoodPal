//! HTML pages (maud) and the embedded stylesheet.

use crate::db::{ALLERGENS, Ingredient, Item, Recipe};
use crate::nutrition::{self, UNITS, fmt_qty};
use maud::{DOCTYPE, Html, html};

/// Raw recipe form fields, kept as strings so a rejected form can be shown again as typed.
#[derive(Default)]
pub struct RecipeForm {
    pub title: String,
    pub servings: String,
    pub steps: String,
    pub rows: Vec<RowForm>,
}

#[derive(Default)]
pub struct RowForm {
    pub ingredient_id: String,
    pub quantity: String,
    pub unit: String,
}

impl RecipeForm {
    pub fn blank() -> Self {
        RecipeForm { servings: "4".into(), rows: vec![RowForm::default()], ..Default::default() }
    }

    pub fn from_db(r: &Recipe, items: &[Item]) -> Self {
        RecipeForm {
            title: r.title.clone(),
            servings: r.servings.to_string(),
            steps: r.steps.clone(),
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
        IngredientForm { kcal: zero(), protein: zero(), fat: zero(), carbs: zero(), ..Default::default() }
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

fn layout(title: &str, active: &str, body: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) " - FoodPal" }
                link rel="stylesheet" href="/style.css";
            }
            body {
                header {
                    div.wrap {
                        a.brand href="/" {
                            svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true" {
                                circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" stroke-width="2" {}
                                circle cx="12" cy="12" r="5" fill="currentColor" {}
                            }
                            "FoodPal"
                        }
                        nav {
                            a href="/" aria-current=[(active == "recipes").then_some("page")] { "Recipes" }
                            a href="/ingredients" aria-current=[(active == "ingredients").then_some("page")] { "Ingredients" }
                            a href="/settings" aria-current=[(active == "settings").then_some("page")] { "Settings" }
                        }
                    }
                }
                main.wrap { (body) }
            }
        }
    }
}

fn alert(error: Option<&str>) -> Html {
    html! { @if let Some(m) = error { p.error role="alert" { (m) } } }
}

fn search_bar(action: &str, q: &str, label: &str, new_href: &str, new_label: &str) -> Html {
    html! {
        div.toolbar {
            form.search method="get" action=(action) role="search" {
                label.sr for="q" { (label) }
                input id="q" type="search" name="q" value=(q) placeholder=(label);
                button.btn.secondary type="submit" { "Search" }
            }
            a.btn href=(new_href) { (new_label) }
        }
    }
}

/// A one-button POST form; `confirm` adds a JS confirmation dialog.
fn post_button(action: &str, label: &str, class: &str, confirm: Option<&str>) -> Html {
    html! {
        form.inline method="post" action=(action)
            onsubmit=[confirm.map(|m| format!("return confirm('{m}')"))] {
            button class={"btn " (class)} type="submit" { (label) }
        }
    }
}

fn servings_label(n: i64) -> &'static str {
    if n == 1 { "serving" } else { "servings" }
}

/// Labels of the given allergen keys, in `ALLERGENS` order.
fn labels(keys: &[&str]) -> Vec<&'static str> {
    ALLERGENS.iter().filter(|(k, _)| keys.contains(k)).map(|(_, l)| *l).collect()
}

fn chips(keys: &[&str]) -> Html {
    html! {
        @if !keys.is_empty() {
            div.chips { span.sr { "Allergens: " } @for l in labels(keys) { span.chip { (l) } } }
        }
    }
}

/// One checkbox per allergen, all named `name`; `selected` are ticked.
fn allergen_checks(name: &str, selected: &[&str]) -> Html {
    html! {
        div.checks {
            @for (key, label) in ALLERGENS {
                label.check { input type="checkbox" name=(name) value=(key) checked[selected.contains(&key)]; span { (label) } }
            }
        }
    }
}

pub fn index(rows: &[(Recipe, f64, Vec<&'static str>)], q: &str, free_of: &[&str]) -> Html {
    layout("Recipes", "recipes", html! {
        form method="get" action="/" role="search" {
            div.toolbar {
                div.search {
                    label.sr for="q" { "Search recipes" }
                    input id="q" type="search" name="q" value=(q) placeholder="Search recipes";
                    button.btn.secondary type="submit" { "Search" }
                }
                a.btn href="/recipes/new" { "New recipe" }
            }
            details.filter open[!free_of.is_empty()] {
                summary { "Filter allergens" }
                p.muted { "Hide recipes that contain any ticked allergen." }
                (allergen_checks("free_of", free_of))
                button.btn.secondary type="submit" { "Apply filter" }
            }
        }
        @if !free_of.is_empty() {
            // shortcut: Clear resets the search box too, so it needs no URL-encoding of the query.
            p.hint { "Hiding recipes with: " strong { (labels(free_of).join(", ")) } a href="/" { "Clear" } }
        }
        @if rows.is_empty() {
            div.empty {
                @if q.is_empty() && free_of.is_empty() {
                    h2 { "No recipes yet" }
                    p.muted { "Create your first recipe and it will show up here." }
                    a.btn href="/recipes/new" { "New recipe" }
                } @else {
                    h2 { "No recipes match" }
                    p.muted { "Try another search or fewer allergen filters." }
                    a.btn.secondary href="/" { "Show all recipes" }
                }
            }
        }
        div.cards {
            @for (r, kcal, allergens) in rows {
                a.card href={"/recipes/" (r.id)} {
                    div.card-top {
                        h2 { (r.title) }
                        @if r.favorite { span.star role="img" aria-label="Favorite" { "\u{2605}" } }
                    }
                    p.meta { (r.servings) " " (servings_label(r.servings)) " \u{b7} " (fmt_qty(kcal.round())) " kcal/serving" }
                    (chips(allergens))
                }
            }
        }
    })
}

fn row(r: &RowForm, ings: &[Ingredient]) -> Html {
    html! {
        div.row {
            select name="ingredient_id" aria-label="Ingredient" {
                option value="" { "Choose ingredient" }
                @for i in ings {
                    option value=(i.id) selected[r.ingredient_id == i.id.to_string()] { (i.name) }
                }
            }
            input name="quantity" type="number" min="0" step="any" placeholder="Quantity" aria-label="Quantity" value=(r.quantity);
            select name="unit" aria-label="Unit" {
                @for u in UNITS { option value=(u) selected[r.unit == u] { (u) } }
            }
            button.btn.secondary.remove type="button" { "Remove" }
        }
    }
}

// XSS-SAFETY (both scripts): hardcoded strings, no user input.
const RECIPE_JS: Html = Html::from_already_escaped_const("
const rows = document.getElementById('rows'), tpl = document.getElementById('row-tpl');
document.getElementById('add').onclick = () => rows.append(tpl.content.cloneNode(true));
rows.onclick = e => { if (e.target.classList.contains('remove')) e.target.closest('.row').remove(); };
");

pub fn recipe_form(action: &str, heading: &str, f: &RecipeForm, ings: &[Ingredient], error: Option<&str>) -> Html {
    let cancel = if action == "/recipes" { "/" } else { action };
    layout(heading, "recipes", html! {
        h1 { (heading) }
        (alert(error))
        @if ings.is_empty() {
            p.note { "There are no ingredients yet. " a href="/ingredients/new" { "Create an ingredient" } " first, then add it to a recipe." }
        }
        form.panel method="post" action=(action) {
            label for="title" { "Title" }
            input id="title" name="title" required value=(f.title);
            label for="servings" { "Servings" }
            input id="servings" name="servings" type="number" min="1" step="1" required value=(f.servings);
            fieldset {
                legend { "Ingredients" }
                div id="rows" { @for r in &f.rows { (row(r, ings)) } }
                button.btn.secondary id="add" type="button" { "Add ingredient" }
            }
            label for="steps" { "Steps (one per line)" }
            textarea id="steps" name="steps" rows="8" { (f.steps) }
            div.actions {
                button.btn type="submit" { "Save" }
                a.btn.secondary href=(cancel) { "Cancel" }
            }
        }
        template id="row-tpl" { (row(&RowForm::default(), ings)) }
        script { (RECIPE_JS) }
    })
}

/// `n` is the number of servings to display (quantities and totals are rescaled to it).
pub fn recipe(r: &Recipe, items: &[Item], n: i64, allergens: &[&str]) -> Html {
    let base = nutrition::totals(items);
    let whole = base.scaled(n as f64 / r.servings as f64);
    let per = base.scaled(1.0 / r.servings as f64);
    let id = r.id;
    let one = |v: f64| fmt_qty((v * 10.0).round() / 10.0);
    let stats = [("Calories", "kcal", per.kcal.round()), ("Protein", "g", per.protein), ("Fat", "g", per.fat), ("Carbs", "g", per.carbs)];
    layout(&r.title, "recipes", html! {
        h1.title {
            (r.title)
            @if r.favorite { span.star role="img" aria-label="Favorite" { "\u{2605}" } }
        }
        div.actions {
            a.btn href={"/recipes/" (id) "/edit"} { "Edit" }
            (post_button(&format!("/recipes/{id}/favorite"), if r.favorite { "Remove favorite" } else { "Add to favorites" }, "secondary", None))
            (post_button(&format!("/recipes/{id}/clone"), "Clone", "secondary", None))
            span.push { (post_button(&format!("/recipes/{id}/delete"), "Delete", "danger", Some("Delete this recipe?"))) }
        }
        form.scale method="get" action={"/recipes/" (id)} {
            label for="servings" { "Servings" }
            div.stepper {
                @if n > 1 {
                    a.step href={"/recipes/" (id) "?servings=" (n - 1)} aria-label="Fewer servings" { "\u{2212}" }
                } @else {
                    span.step.off aria-hidden="true" { "\u{2212}" }
                }
                input id="servings" name="servings" type="number" inputmode="numeric" min="1" step="1" value=(n);
                a.step href={"/recipes/" (id) "?servings=" (n.saturating_add(1))} aria-label="More servings" { "+" }
            }
            button.btn.secondary.sm type="submit" { "Update" }
        }
        h2 { "Ingredients" }
        @if items.is_empty() {
            p.muted { "No ingredients." }
        } @else {
            ul.ingredients {
                @for i in items {
                    li { span.qty { (fmt_qty(nutrition::scale(i.quantity, r.servings, n))) " " (i.unit) } span { (i.ingredient.name) } }
                }
            }
        }
        h2 { "Allergens" }
        @if allergens.is_empty() { p.muted { "No known allergens" } } @else { (chips(allergens)) }
        h2 { "Nutrition " span.sub { "per serving" } }
        div.stats {
            @for (label, unit, value) in stats {
                div.stat { strong.num { (one(value)) span.unit { (unit) } } span.lbl { (label) } }
            }
        }
        p.muted.total {
            "Total for " (n) " " (servings_label(n)) ": " (fmt_qty(whole.kcal.round())) " kcal \u{b7} " (one(whole.protein)) " g protein \u{b7} "
            (one(whole.fat)) " g fat \u{b7} " (one(whole.carbs)) " g carbs"
        }
        @if base.skipped { p.muted { "Some ingredients counted by piece are not included." } }
        @let steps: Vec<&str> = r.steps.lines().filter(|l| !l.trim().is_empty()).collect();
        @if !steps.is_empty() {
            h2 { "Steps" }
            ol.steps { @for s in steps { li { (s) } } }
        }
    })
}

pub fn ingredients(list: &[Ingredient], q: &str, error: Option<&str>) -> Html {
    layout("Ingredients", "ingredients", html! {
        (search_bar("/ingredients", q, "Search ingredients", "/ingredients/new", "New ingredient"))
        (alert(error))
        @if list.is_empty() {
            div.empty {
                @if q.is_empty() {
                    h2 { "No ingredients yet" }
                    p.muted { "Add ingredients with their nutrition, then use them in recipes." }
                    a.btn href="/ingredients/new" { "New ingredient" }
                } @else {
                    h2 { "No ingredients match" }
                    p.muted { "Try another search." }
                }
            }
        } @else {
            p.muted { "Nutrition per 100 g" }
            ul.list {
                @for i in list {
                    li.item {
                        div.item-head {
                            strong.item-name { (i.name) }
                            div.item-actions {
                                a.btn.secondary.sm href={"/ingredients/" (i.id) "/edit"} { "Edit" }
                                (post_button(&format!("/ingredients/{}/delete", i.id), "Delete", "danger sm", Some("Delete this ingredient?")))
                            }
                        }
                        p.item-stats {
                            (fmt_qty(i.kcal)) " kcal \u{b7} " (fmt_qty(i.protein)) " g protein \u{b7} "
                            (fmt_qty(i.fat)) " g fat \u{b7} " (fmt_qty(i.carbs)) " g carbs"
                        }
                        (chips(&i.allergens))
                    }
                }
            }
        }
    })
}

// XSS-SAFETY: hardcoded string, no user input (fetched values are only set through textContent).
const LOOKUP_JS: Html = Html::from_already_escaped_const("
const $ = id => document.getElementById(id), status = $('status'), out = $('hits');
const fill = h => { for (const k of ['kcal', 'protein', 'fat', 'carbs']) $(k).value = h[k]; };
// Opens in a new tab so the half-filled form is not lost.
const settingsLink = () => { const a = document.createElement('a'); a.href = '/settings'; a.target = '_blank'; a.rel = 'noopener'; a.textContent = 'Settings'; return a; };

$('lookup').onclick = async () => {
  const q = $('name').value.trim();
  out.replaceChildren();
  if (!q) { status.textContent = 'Type a name first.'; return; }
  status.textContent = 'Searching...';
  try {
    const r = await fetch('/api/lookup?q=' + encodeURIComponent(q));
    if (r.status === 429) { status.replaceChildren('Lookup limit reached. Add your own API key in ', settingsLink(), ', or enter values manually.'); return; }
    if (r.status === 403) { status.replaceChildren('USDA rejected the API key. Check ', settingsLink(), '.'); return; }
    if (!r.ok) throw new Error(r.status);
    const hits = await r.json();
    status.textContent = hits.length ? 'Pick a result to fill in the values:' : 'No results, enter values manually.';
    for (const h of hits) {
      const b = document.createElement('button'), n = document.createElement('strong'), d = document.createElement('span');
      b.type = 'button';
      b.className = 'hit';
      n.textContent = h.name;
      d.textContent = Math.round(h.kcal) + ' kcal \\u00b7 ' + h.protein + ' g protein \\u00b7 ' + h.fat + ' g fat \\u00b7 ' + h.carbs + ' g carbs';
      b.append(n, d);
      b.onclick = () => fill(h);
      out.append(b);
    }
  } catch (e) {
    status.textContent = 'Lookup failed, enter values manually';
  }
};

$('scan').onclick = async () => {
  const code = $('barcode').value.trim();
  out.replaceChildren();
  if (!/^[0-9]{8,14}$/.test(code)) { status.textContent = 'Enter a barcode of 8 to 14 digits.'; return; }
  status.textContent = 'Looking up barcode...';
  try {
    const r = await fetch('/api/barcode/' + code);
    if (r.status === 404) { status.textContent = 'No product found for this barcode'; return; }
    if (!r.ok) throw new Error(r.status);
    const p = await r.json();
    if (!$('name').value.trim()) $('name').value = p.name;
    fill(p);
    for (const c of document.querySelectorAll('input[name=allergens]')) c.checked = p.allergens.includes(c.value);
    status.textContent = 'Filled from Open Food Facts' + (p.name ? ': ' + p.name : '');
  } catch (e) {
    status.textContent = 'Lookup failed, enter values manually';
  }
};

// Enter in the barcode box looks it up instead of saving the form.
$('barcode').onkeydown = e => { if (e.key === 'Enter') { e.preventDefault(); $('scan').click(); } };
");

pub fn ingredient_form(action: &str, heading: &str, f: &IngredientForm, error: Option<&str>) -> Html {
    let num = |id: &str, label: &str, value: &str| {
        html! {
            div {
                label for=(id) { (label) }
                input id=(id) name=(id) type="number" min="0" step="any" required value=(value);
            }
        }
    };
    layout(heading, "ingredients", html! {
        h1 { (heading) }
        (alert(error))
        form.panel method="post" action=(action) {
            label for="name" { "Name" }
            input id="name" name="name" required value=(f.name);
            div.lookup role="group" aria-labelledby="lookup-title" {
                h2 id="lookup-title" { "Fill from database" }
                p.muted { "Search by the name above in USDA FoodData Central, or look up a barcode on Open Food Facts." }
                button.btn.secondary id="lookup" type="button" { "Look up nutrition" }
                label for="barcode" { "Barcode" }
                div.field-row {
                    input id="barcode" type="text" inputmode="numeric" maxlength="14" autocomplete="off" placeholder="e.g. 3017624010701";
                    button.btn.secondary id="scan" type="button" { "Look up barcode" }
                }
                p.status.muted id="status" aria-live="polite" {}
                div.hits id="hits" {}
            }
            div.grid2 {
                (num("kcal", "Calories (kcal per 100 g)", &f.kcal))
                (num("protein", "Protein (g per 100 g)", &f.protein))
                (num("fat", "Fat (g per 100 g)", &f.fat))
                (num("carbs", "Carbs (g per 100 g)", &f.carbs))
            }
            fieldset {
                legend { "Allergens" }
                (allergen_checks("allergens", &f.allergens))
            }
            div.actions {
                button.btn type="submit" { "Save" }
                a.btn.secondary href="/ingredients" { "Cancel" }
            }
        }
        script { (LOOKUP_JS) }
    })
}

/// `source` says where the active USDA key comes from; `masked` is its masked form (never the key itself).
/// `saved` is true when the key comes from the database, which is what "Remove" deletes.
pub fn settings(source: &str, masked: Option<&str>, saved: bool, notice: Option<&str>, error: Option<&str>) -> Html {
    layout("Settings", "settings", html! {
        h1 { "Settings" }
        (alert(error))
        @if let Some(m) = notice { p.note role="status" { (m) } }
        section.panel aria-labelledby="usda-title" {
            h2 id="usda-title" { "USDA FoodData Central API key" }
            p {
                "Looking up nutrition by name uses USDA FoodData Central. Without a key of your own it shares the public DEMO_KEY (about 30 lookups per hour). "
                "Get a free key at "
                a href="https://fdc.nal.usda.gov/api-key-signup" rel="noopener" target="_blank" { "fdc.nal.usda.gov/api-key-signup" }
                "."
            }
            p.key-status {
                "Active key: " strong { (source) }
                @if let Some(m) = masked { span.mask { (m) } }
            }
            form method="post" action="/settings" {
                label for="usda_api_key" { "API key" }
                div.field-row {
                    input id="usda_api_key" name="usda_api_key" type="password" autocomplete="off" maxlength="100" required placeholder="Paste your API key";
                    button.btn type="submit" { "Save" }
                }
            }
            @if saved { div.actions { (post_button("/settings/remove", "Remove saved key", "danger sm", Some("Remove the saved API key?"))) } }
        }
    })
}

pub fn not_found() -> Html {
    layout("Not found", "", html! {
        h1 { "Not found" }
        p { "We could not find that page." }
        a.btn href="/" { "Back to recipes" }
    })
}

pub fn server_error() -> Html {
    layout("Error", "", html! {
        h1 { "Something went wrong" }
        p { "The server hit an unexpected error. Please try again." }
        a.btn href="/" { "Back to recipes" }
    })
}

pub const CSS: &str = r#"
:root { color-scheme: light dark; --bg: #f4f5f1; --card: #fff; --tile: #eef3ee; --text: #1c241f; --muted: #56615a;
  --line: #dfe4de; --line-strong: #b4beb6; --accent: #2f7d4f; --accent-hover: #256640; --on-accent: #fff; --danger: #b3261e; --star: #9a6700;
  --chip-bg: #fdf0d0; --chip-text: #6a4100; --chip-line: #ecce8a;
  --shadow: 0 1px 2px rgb(20 40 28 / .06), 0 1px 3px rgb(20 40 28 / .08); --lift: 0 8px 24px rgb(20 40 28 / .14);
  --r: 12px; --r-sm: 8px; }
@media (prefers-color-scheme: dark) {
  :root { --bg: #111612; --card: #1a211c; --tile: #222b24; --text: #e7ece8; --muted: #a2ada5; --line: #2c352f; --line-strong: #4b5850;
    --accent: #5fbf86; --accent-hover: #7bd09f; --on-accent: #0d1a12; --danger: #f2877f; --star: #f0b429;
    --chip-bg: #3a2b0c; --chip-text: #f6d28a; --chip-line: #6b4f17;
    --shadow: 0 1px 2px rgb(0 0 0 / .4); --lift: 0 8px 24px rgb(0 0 0 / .5); }
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--text); font: 1rem/1.5 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
a { color: var(--accent); }
h1 { font-size: 1.75rem; line-height: 1.25; margin: 0 0 1rem; overflow-wrap: anywhere; }
h2 { font-size: 1.15rem; margin: 2rem 0 .5rem; }
p { margin: 0 0 1rem; }
.wrap { max-width: 960px; margin: 0 auto; padding: 0 1rem; }
main.wrap { padding-top: 1.5rem; padding-bottom: 3rem; }
:focus-visible { outline: 3px solid var(--accent); outline-offset: 2px; }
.muted { color: var(--muted); }
.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
.star { color: var(--star); }

header { background: var(--card); border-bottom: 1px solid var(--line); box-shadow: var(--shadow); }
header .wrap { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: .5rem 1rem; padding-top: .5rem; padding-bottom: .5rem; }
.brand { display: flex; align-items: center; gap: .5rem; font-weight: 700; font-size: 1.2rem; color: var(--text); text-decoration: none; }
.brand svg { color: var(--accent); }
nav { display: flex; gap: .25rem; }
nav a { padding: .4rem .9rem; border-radius: 999px; color: var(--muted); font-weight: 600; text-decoration: none; }
nav a:hover { background: var(--tile); color: var(--text); }
nav a[aria-current] { background: var(--accent); color: var(--on-accent); }

.btn { display: inline-flex; align-items: center; justify-content: center; min-height: 2.5rem; padding: .5rem 1rem; border: 1px solid var(--accent);
  border-radius: var(--r-sm); background: var(--accent); color: var(--on-accent); font: inherit; font-weight: 600; line-height: 1.25; text-decoration: none; cursor: pointer; }
.btn:hover { background: var(--accent-hover); border-color: var(--accent-hover); }
.btn.secondary { background: var(--card); color: var(--text); border-color: var(--line-strong); }
.btn.secondary:hover { background: var(--card); border-color: var(--accent); color: var(--accent); }
.btn.danger { background: transparent; color: var(--danger); border-color: var(--danger); }
.btn.danger:hover { background: color-mix(in srgb, var(--danger) 12%, transparent); border-color: var(--danger); }
.btn.sm { min-height: 2rem; padding: .25rem .75rem; font-size: .9rem; }
form.inline { display: inline; margin: 0; }

.toolbar { display: flex; flex-wrap: wrap; gap: .75rem; align-items: center; justify-content: space-between; margin-bottom: 1rem; }
.search { display: flex; gap: .5rem; flex: 1; min-width: min(14rem, 100%); }
.actions { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; margin: 1rem 0 0; }
.actions .push { margin-left: auto; }
h1.title { display: flex; align-items: center; gap: .5rem; margin-bottom: .5rem; }

.card, .panel, .stat, .list, .ingredients, .steps { background: var(--card); border: 1px solid var(--line); border-radius: var(--r); box-shadow: var(--shadow); }
.cards { display: grid; gap: 1rem; grid-template-columns: repeat(auto-fill, minmax(min(240px, 100%), 1fr)); }
.card { display: flex; flex-direction: column; gap: .5rem; padding: 1rem 1.25rem; color: inherit; text-decoration: none; }
a.card:hover, a.card:focus-visible { border-color: var(--accent); box-shadow: var(--lift); transform: translateY(-2px); }
.card-top { display: flex; align-items: flex-start; justify-content: space-between; gap: .5rem; }
.card h2 { margin: 0; font-size: 1.1rem; line-height: 1.3; overflow-wrap: anywhere; }
.meta { margin: 0; color: var(--muted); font-size: .9rem; }
.card .chips { margin-top: auto; }
.panel { padding: 1rem 1.25rem 1.25rem; }
.empty { padding: 2.5rem 1rem; text-align: center; background: var(--card); border: 1px dashed var(--line-strong); border-radius: var(--r); }
.empty h2 { margin: 0 0 .25rem; }

.chips { display: flex; flex-wrap: wrap; gap: .25rem; }
.chip { display: inline-block; padding: 0 .6rem; border: 1px solid var(--chip-line); border-radius: 999px; background: var(--chip-bg);
  color: var(--chip-text); font-size: .8rem; font-weight: 600; line-height: 1.5; }
.card .chip { padding: 0 .5rem; font-size: .75rem; }
.hint { display: flex; flex-wrap: wrap; gap: .25rem .5rem; padding: .5rem .75rem; border-radius: var(--r-sm); background: var(--chip-bg); color: var(--chip-text); }
.hint a { margin-left: auto; color: inherit; font-weight: 600; }

label { display: block; font-weight: 600; margin: 1rem 0 .25rem; }
label.sr { margin: 0; }
input, select, textarea { width: 100%; min-height: 2.5rem; padding: .5rem .75rem; border: 1px solid var(--line-strong); border-radius: var(--r-sm);
  background: var(--bg); color: var(--text); font: inherit; }
input[type=checkbox] { flex: none; width: 1.15rem; min-height: 0; height: 1.15rem; margin: 0; accent-color: var(--accent); }
fieldset { min-width: 0; border: 1px solid var(--line); border-radius: var(--r-sm); padding: .75rem; margin: 1.25rem 0 0; }
legend { font-weight: 600; padding: 0 .25rem; }
.row { display: grid; grid-template-columns: 1fr 7rem 6rem auto; gap: .5rem; margin-bottom: .5rem; }
.grid2 { display: grid; grid-template-columns: 1fr 1fr; gap: 0 1rem; }
.checks { display: grid; grid-template-columns: repeat(auto-fill, minmax(8.5rem, 1fr)); gap: .125rem .5rem; }
.check { display: flex; align-items: center; gap: .5rem; min-height: 2.5rem; margin: 0; padding: 0 .5rem; border-radius: var(--r-sm); font-weight: 500; cursor: pointer; }
.check:hover { background: var(--tile); }
details.filter { margin-bottom: 1rem; padding: .25rem 1rem .5rem; background: var(--card); border: 1px solid var(--line); border-radius: var(--r); box-shadow: var(--shadow); }
.filter summary { min-height: 2.5rem; padding: .5rem 0; font-weight: 600; cursor: pointer; }
.filter .btn { margin-top: .5rem; }

.panel > h2:first-child { margin-top: 0; }
.key-status { margin-bottom: .25rem; }
.mask { margin-left: .5rem; color: var(--muted); font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }

.lookup { margin-top: 1.25rem; padding: 1rem; background: var(--tile); border: 1px solid var(--line); border-radius: var(--r); }
.lookup h2 { margin: 0 0 .25rem; font-size: 1rem; }
.lookup input { background: var(--card); }
.lookup p { margin-bottom: .75rem; }
.field-row { display: flex; gap: .5rem; }
.field-row input { flex: 1; min-width: 0; }
.lookup p.status { margin: 0; }
.lookup p.status:not(:empty) { margin-top: .75rem; }
.hits { display: grid; gap: .5rem; }
.hits:not(:empty) { margin-top: .5rem; }
.hit { display: flex; flex-direction: column; gap: .125rem; width: 100%; padding: .5rem .75rem; border: 1px solid var(--line-strong); border-radius: var(--r-sm);
  background: var(--card); color: var(--text); font: inherit; text-align: left; cursor: pointer; }
.hit:hover { border-color: var(--accent); }
.hit span { color: var(--muted); font-size: .875rem; }

.error, .note { margin: 0 0 1rem; padding: .75rem 1rem; background: var(--card); border-left: 4px solid var(--accent); border-radius: var(--r-sm); box-shadow: var(--shadow); }
.error { border-left-color: var(--danger); color: var(--danger); font-weight: 600; }

.scale { display: flex; flex-wrap: wrap; align-items: center; gap: .5rem .75rem; margin: 1.25rem 0 0; }
.scale label { margin: 0; }
.stepper { display: inline-flex; background: var(--card); border: 1px solid var(--line-strong); border-radius: var(--r-sm); overflow: hidden; }
.stepper:focus-within { outline: 3px solid var(--accent); outline-offset: 2px; }
.stepper input { width: 3.5rem; border: 0; border-radius: 0; background: transparent; text-align: center; -moz-appearance: textfield; outline: none; }
.stepper input::-webkit-inner-spin-button, .stepper input::-webkit-outer-spin-button { -webkit-appearance: none; margin: 0; }
.step { display: flex; align-items: center; justify-content: center; width: 2.5rem; color: var(--accent); font-size: 1.25rem; font-weight: 700; text-decoration: none; user-select: none; }
a.step:hover { background: var(--tile); }
.step.off { color: var(--muted); opacity: .5; }

.ingredients { list-style: none; margin: 0; padding: .25rem 1.25rem; }
.ingredients li { display: grid; grid-template-columns: 7rem 1fr; gap: 1rem; padding: .6rem 0; border-bottom: 1px solid var(--line); overflow-wrap: anywhere; }
.ingredients li:last-child { border-bottom: 0; }
.qty { font-weight: 700; text-align: right; font-variant-numeric: tabular-nums; }
.stats { display: grid; gap: .75rem; grid-template-columns: repeat(auto-fit, minmax(7.5rem, 1fr)); }
.stat { display: flex; flex-direction: column; padding: .75rem 1rem; }
.stat .num { font-size: 1.75rem; line-height: 1.2; font-variant-numeric: tabular-nums; }
.unit { margin-left: .25rem; color: var(--muted); font-size: .9rem; font-weight: 600; }
.stat .lbl { color: var(--muted); font-size: .85rem; }
.sub { color: var(--muted); font-size: .9rem; font-weight: 400; }
.total { margin-top: .75rem; font-size: .9rem; }
.steps { margin: 0; padding: 1rem 1.25rem 1rem 2.75rem; }
.steps li { padding-left: .25rem; margin-bottom: .75rem; line-height: 1.6; overflow-wrap: anywhere; }
.steps li:last-child { margin-bottom: 0; }
.steps li::marker { color: var(--accent); font-weight: 700; }

.list { list-style: none; margin: 0; padding: 0; overflow: hidden; }
.item { padding: .75rem 1.25rem; border-bottom: 1px solid var(--line); }
.item:last-child { border-bottom: 0; }
.item-head { display: flex; align-items: center; justify-content: space-between; gap: .75rem; }
.item-name { min-width: 0; overflow-wrap: anywhere; }
.item-actions { display: flex; flex: none; gap: .5rem; }
.item-stats { margin: .125rem 0 .25rem; color: var(--muted); font-size: .9rem; }
.item .chips { margin-top: .25rem; }

@media (prefers-reduced-motion: no-preference) {
  .btn, .card, nav a, .step, .check, .hit { transition: background-color .15s, border-color .15s, color .15s, box-shadow .2s, transform .2s; }
}
@media (max-width: 560px) {
  h1 { font-size: 1.5rem; }
  nav { width: 100%; }
  nav a { flex: 1; padding-inline: .5rem; text-align: center; }
  .grid2 { grid-template-columns: 1fr; }
  .row { grid-template-columns: 1fr 1fr; padding-bottom: .75rem; margin-bottom: .75rem; border-bottom: 1px solid var(--line); }
  .row select:first-child, .row .remove { grid-column: 1 / -1; }
  .field-row { flex-wrap: wrap; }
  .field-row input { flex-basis: 100%; }
  .actions .push { margin-left: 0; }
}
"#;
