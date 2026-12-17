//! Shopping list units: which amounts can be added up, and how an amount is shown.

use crate::nutrition::fmt_qty;

/// An amount in the unit it is stored in: masses in g, volumes in ml, every other unit as it is.
/// Amounts of the same ingredient add up exactly when their stored units are equal, so 500 g and 1 kg
/// make 1500 g, 2 pc and 3 pc make 5 pc, but 2 pc and 1 cup stay apart (there is no honest conversion).
pub fn to_base(quantity: f64, unit: &str) -> (f64, &str) {
    match unit {
        "kg" => (quantity * 1000.0, "g"),
        "l" => (quantity * 1000.0, "ml"),
        _ => (quantity, unit),
    }
}

/// (number, unit) of a stored amount as shown. Grams and millilitres are rounded the way a shopper reads them
/// (whole numbers from 10 up, one decimal below), then 1000 g and more show as kg, 1000 ml and more as l.
pub fn show(quantity: f64, unit: &str) -> (String, String) {
    let mass_or_volume = matches!(unit, "g" | "ml");
    let quantity = match quantity {
        q if !mass_or_volume => q,
        q if q >= 10.0 => q.round(),
        q => (q * 10.0).round() / 10.0,
    };
    // Judge the rounded text, so 999.999 g reads "1 kg" and not "1000 g".
    let shown = fmt_qty(quantity);
    let large = mass_or_volume && shown.parse::<f64>().is_ok_and(|q| q >= 1000.0);
    match (unit, large) {
        ("g", true) => (fmt_qty(quantity / 1000.0), "kg".into()),
        ("ml", true) => (fmt_qty(quantity / 1000.0), "l".into()),
        _ => (shown, unit.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masses_and_volumes_are_stored_in_g_and_ml() {
        assert_eq!(to_base(1.5, "kg"), (1500.0, "g"));
        assert_eq!(to_base(250.0, "g"), (250.0, "g"));
        assert_eq!(to_base(0.25, "l"), (250.0, "ml"));
        assert_eq!(to_base(30.0, "ml"), (30.0, "ml"));
        for unit in ["tsp", "tbsp", "cup", "pc"] {
            assert_eq!(to_base(2.0, unit), (2.0, unit), "{unit} stays as it is");
        }
    }

    #[test]
    fn large_amounts_are_shown_as_kg_and_l() {
        let s = |q, u| show(q, u);
        assert_eq!(s(1500.0, "g"), ("1.5".to_string(), "kg".to_string()));
        assert_eq!(s(1000.0, "g"), ("1".to_string(), "kg".to_string()));
        assert_eq!(s(999.0, "g"), ("999".to_string(), "g".to_string()));
        assert_eq!(s(999.999, "g"), ("1".to_string(), "kg".to_string()));
        assert_eq!(s(1200.0, "ml"), ("1.2".to_string(), "l".to_string()));
        assert_eq!(s(250.0, "ml"), ("250".to_string(), "ml".to_string()));
        assert_eq!(s(333.333, "g"), ("333".to_string(), "g".to_string()), "whole grams from 10 up");
        assert_eq!(s(66.666, "ml"), ("67".to_string(), "ml".to_string()));
        assert_eq!(s(2.46, "g"), ("2.5".to_string(), "g".to_string()), "one decimal below 10");
        assert_eq!(s(2133.0, "g"), ("2.13".to_string(), "kg".to_string()));
        assert_eq!(s(0.5, "tsp"), ("0.5".to_string(), "tsp".to_string()), "other units are shown as they are");
        assert_eq!(s(1.3333, "cup"), ("1.33".to_string(), "cup".to_string()));
        assert_eq!(s(5000.0, "pc"), ("5000".to_string(), "pc".to_string()), "only g and ml are converted");
        assert_eq!(s(12345.0, "tsp"), ("12345".to_string(), "tsp".to_string()));
        assert_eq!(s(0.0, "g"), ("0".to_string(), "g".to_string()));
    }

    #[test]
    fn adding_amounts_in_the_stored_unit_round_trips() {
        // 500 g + 1 kg, as the shopping list does it.
        let (a, ua) = to_base(500.0, "g");
        let (b, ub) = to_base(1.0, "kg");
        assert_eq!(ua, ub);
        assert_eq!(show(a + b, ua), ("1.5".to_string(), "kg".to_string()));
    }
}
