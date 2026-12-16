//! HTML pages (maud) and the embedded stylesheet.

use crate::db::{Ingredient, Item, Recipe};
use crate::nutrition::{self, UNITS, fmt_qty};
use maud::{DOCTYPE, Html, html};
use serde::Deserialize;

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

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct IngredientForm {
    pub name: String,
    pub kcal: String,
    pub protein: String,
    pub fat: String,
    pub carbs: String,
}

impl IngredientForm {
    pub fn blank() -> Self {
        let zero = || "0".to_string();
        IngredientForm { name: String::new(), kcal: zero(), protein: zero(), fat: zero(), carbs: zero() }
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
                        a.brand href="/" { "FoodPal" }
                        nav {
                            a href="/" aria-current=[(active == "recipes").then_some("page")] { "Recipes" }
                            a href="/ingredients" aria-current=[(active == "ingredients").then_some("page")] { "Ingredients" }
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

pub fn index(rows: &[(Recipe, f64)], q: &str) -> Html {
    layout("Recipes", "recipes", html! {
        (search_bar("/", q, "Search recipes", "/recipes/new", "New recipe"))
        @if rows.is_empty() {
            p.muted { @if q.is_empty() { "No recipes yet. Create your first one!" } @else { "No recipes match your search." } }
        }
        div.cards {
            @for (r, kcal) in rows {
                a.card href={"/recipes/" (r.id)} {
                    h2 {
                        (r.title)
                        @if r.favorite { " " span.star role="img" aria-label="Favorite" { "\u{2605}" } }
                    }
                    p.muted { (r.servings) " " (servings_label(r.servings)) " \u{b7} " (fmt_qty(kcal.round())) " kcal per serving" }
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

fn nutrition_row(label: &str, unit: &str, whole: f64, per_serving: f64) -> Html {
    html! {
        tr {
            th scope="row" { (label) }
            td.num { (fmt_qty(whole)) " " (unit) }
            td.num { (fmt_qty(per_serving)) " " (unit) }
        }
    }
}

/// `n` is the number of servings to display (quantities and totals are rescaled to it).
pub fn recipe(r: &Recipe, items: &[Item], n: i64) -> Html {
    let base = nutrition::totals(items);
    let whole = base.scaled(n as f64 / r.servings as f64);
    let per = base.scaled(1.0 / r.servings as f64);
    let id = r.id;
    layout(&r.title, "recipes", html! {
        h1 {
            (r.title)
            @if r.favorite { " " span.star role="img" aria-label="Favorite" { "\u{2605}" } }
        }
        div.actions {
            a.btn href={"/recipes/" (id) "/edit"} { "Edit" }
            (post_button(&format!("/recipes/{id}/favorite"), if r.favorite { "Remove favorite" } else { "Add to favorites" }, "secondary", None))
            (post_button(&format!("/recipes/{id}/clone"), "Clone", "secondary", None))
            (post_button(&format!("/recipes/{id}/delete"), "Delete", "danger", Some("Delete this recipe?")))
        }
        form.scale method="get" action={"/recipes/" (id)} {
            label for="servings" { "Servings" }
            input id="servings" name="servings" type="number" min="1" step="1" value=(n);
            button.btn.secondary type="submit" { "Update" }
        }
        h2 { "Ingredients" }
        @if items.is_empty() {
            p.muted { "No ingredients." }
        } @else {
            ul.ingredients {
                @for i in items {
                    li { strong { (fmt_qty(nutrition::scale(i.quantity, r.servings, n))) " " (i.unit) } " " (i.ingredient.name) }
                }
            }
        }
        h2 { "Nutrition" }
        div.table-wrap {
            table {
                thead {
                    tr {
                        th { span.sr { "Nutrient" } }
                        th.num { "Total" }
                        th.num { "Per serving" }
                    }
                }
                tbody {
                    (nutrition_row("Calories", "kcal", whole.kcal.round(), per.kcal.round()))
                    (nutrition_row("Protein", "g", whole.protein, per.protein))
                    (nutrition_row("Fat", "g", whole.fat, per.fat))
                    (nutrition_row("Carbs", "g", whole.carbs, per.carbs))
                }
            }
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
            p.muted { @if q.is_empty() { "No ingredients yet." } @else { "No ingredients match your search." } }
        } @else {
            div.table-wrap {
                table {
                    caption { "Nutrition per 100 g" }
                    thead {
                        tr {
                            th { "Name" }
                            th.num { "kcal" }
                            th.num { "Protein (g)" }
                            th.num { "Fat (g)" }
                            th.num { "Carbs (g)" }
                            th { span.sr { "Actions" } }
                        }
                    }
                    tbody {
                        @for i in list {
                            tr {
                                th scope="row" { (i.name) }
                                td.num { (fmt_qty(i.kcal)) }
                                td.num { (fmt_qty(i.protein)) }
                                td.num { (fmt_qty(i.fat)) }
                                td.num { (fmt_qty(i.carbs)) }
                                td.num {
                                    a.btn.secondary href={"/ingredients/" (i.id) "/edit"} { "Edit" }
                                    (post_button(&format!("/ingredients/{}/delete", i.id), "Delete", "danger", Some("Delete this ingredient?")))
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

const LOOKUP_JS: Html = Html::from_already_escaped_const("
const out = document.getElementById('hits');
document.getElementById('lookup').onclick = async () => {
  const q = document.getElementById('name').value.trim();
  if (!q) { out.textContent = 'Type a name first.'; return; }
  out.textContent = 'Searching...';
  try {
    const r = await fetch('/api/lookup?q=' + encodeURIComponent(q));
    if (!r.ok) throw new Error(r.status);
    const hits = await r.json();
    out.textContent = hits.length ? 'Pick a result to fill in the values:' : 'No results, enter values manually.';
    for (const h of hits) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'btn secondary';
      b.textContent = h.name + ' (' + Math.round(h.kcal) + ' kcal/100 g)';
      b.onclick = () => { for (const k of ['kcal', 'protein', 'fat', 'carbs']) document.getElementById(k).value = h[k]; };
      out.append(b);
    }
  } catch (e) {
    out.textContent = 'Lookup failed, enter values manually';
  }
};
");

pub fn ingredient_form(action: &str, heading: &str, f: &IngredientForm, error: Option<&str>) -> Html {
    let num = |id: &str, label: &str, value: &str| {
        html! {
            label for=(id) { (label) }
            input id=(id) name=(id) type="number" min="0" step="any" required value=(value);
        }
    };
    layout(heading, "ingredients", html! {
        h1 { (heading) }
        (alert(error))
        form.panel method="post" action=(action) {
            label for="name" { "Name" }
            input id="name" name="name" required value=(f.name);
            p {
                button.btn.secondary id="lookup" type="button" { "Look up nutrition" }
                " (uses Open Food Facts)"
            }
            div id="hits" class="hits" aria-live="polite" {}
            (num("kcal", "Calories (kcal per 100 g)", &f.kcal))
            (num("protein", "Protein (g per 100 g)", &f.protein))
            (num("fat", "Fat (g per 100 g)", &f.fat))
            (num("carbs", "Carbs (g per 100 g)", &f.carbs))
            div.actions {
                button.btn type="submit" { "Save" }
                a.btn.secondary href="/ingredients" { "Cancel" }
            }
        }
        script { (LOOKUP_JS) }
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
:root { color-scheme: light dark; --bg: #f4f5f2; --card: #fff; --text: #1d2420; --muted: #5b655f; --line: #d9dfd9;
  --accent: #2f7d4f; --on-accent: #fff; --danger: #b3261e; --star: #9a6700; }
@media (prefers-color-scheme: dark) {
  :root { --bg: #121613; --card: #1b211d; --text: #e6ebe7; --muted: #a3ada6; --line: #2f3832;
    --accent: #5fbf86; --on-accent: #0e1a12; --danger: #f2877f; --star: #f0b429; }
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--text); font: 1rem/1.5 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; }
a { color: var(--accent); }
h1 { font-size: 1.75rem; margin: 0 0 1rem; }
h2 { font-size: 1.2rem; margin: 1.75rem 0 .5rem; }
.wrap { max-width: 900px; margin: 0 auto; padding: 0 1rem; }
main.wrap { padding-top: 1.5rem; padding-bottom: 3rem; }
header { background: var(--card); border-bottom: 1px solid var(--line); }
header .wrap { display: flex; align-items: center; justify-content: space-between; gap: 1rem; padding-top: .75rem; padding-bottom: .75rem; }
.brand { font-weight: 700; font-size: 1.25rem; text-decoration: none; }
nav { display: flex; gap: .25rem; }
nav a { padding: .4rem .75rem; border-radius: .5rem; color: var(--text); text-decoration: none; }
nav a[aria-current] { background: var(--accent); color: var(--on-accent); font-weight: 600; }
:focus-visible { outline: 3px solid var(--accent); outline-offset: 2px; }
.muted { color: var(--muted); }
.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
.star { color: var(--star); }

.btn { display: inline-block; padding: .5rem 1rem; border: 1px solid var(--accent); border-radius: .5rem; background: var(--accent);
  color: var(--on-accent); font: inherit; font-weight: 600; text-decoration: none; cursor: pointer; }
.btn.secondary { background: transparent; color: var(--accent); }
.btn.danger { background: transparent; color: var(--danger); border-color: var(--danger); }
.btn:hover { opacity: .8; }

.toolbar { display: flex; flex-wrap: wrap; gap: .75rem; align-items: center; justify-content: space-between; margin-bottom: 1.25rem; }
.search { display: flex; gap: .5rem; flex: 1; min-width: 14rem; }
.actions { display: flex; flex-wrap: wrap; gap: .5rem; align-items: center; margin: 1rem 0 0; }
td .btn { margin-left: .25rem; padding: .3rem .7rem; }
form.inline { display: inline; margin: 0; }

.cards { display: grid; gap: 1rem; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); }
.card, .panel, .table-wrap { background: var(--card); border: 1px solid var(--line); border-radius: .75rem; }
.card { display: block; padding: 1rem; color: inherit; text-decoration: none; }
a.card:hover { border-color: var(--accent); }
.card h2 { margin: 0 0 .25rem; font-size: 1.1rem; }
.card p { margin: 0; }
.panel { padding: 1rem 1.25rem 1.25rem; }

label { display: block; font-weight: 600; margin: 1rem 0 .25rem; }
label.sr { margin: 0; }
input, select, textarea { width: 100%; padding: .5rem .6rem; border: 1px solid var(--muted); border-radius: .5rem;
  background: var(--bg); color: var(--text); font: inherit; }
fieldset { border: 1px solid var(--line); border-radius: .5rem; padding: .75rem; margin: 1rem 0 0; }
legend { font-weight: 600; padding: 0 .25rem; }
.row { display: grid; grid-template-columns: 1fr 7rem 6rem auto; gap: .5rem; margin-bottom: .5rem; }
.hits { display: flex; flex-direction: column; align-items: flex-start; gap: .4rem; margin-bottom: .5rem; }
.scale { display: flex; gap: .5rem; align-items: center; margin: 1rem 0; }
.scale label { margin: 0; }
.scale input { width: 6rem; }

.error, .note { background: var(--card); padding: .75rem 1rem; border-radius: .25rem; border-left: 4px solid var(--accent); }
.error { border-left-color: var(--danger); color: var(--danger); font-weight: 600; }

.table-wrap { overflow-x: auto; }
table { width: 100%; border-collapse: collapse; }
caption { text-align: left; padding: .6rem .75rem 0; color: var(--muted); }
th, td { padding: .6rem .75rem; border-bottom: 1px solid var(--line); text-align: left; }
tbody tr:last-child > * { border-bottom: 0; }
.num { text-align: right; white-space: nowrap; }
ul.ingredients { padding-left: 1.25rem; }
ol.steps { padding-left: 1.5rem; }
ol.steps li { margin-bottom: .5rem; }

@media (max-width: 560px) {
  .row { grid-template-columns: 1fr 1fr; }
  .row select:first-child, .row .remove { grid-column: 1 / -1; }
}
"#;
