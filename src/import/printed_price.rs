//! A price as a bank document prints it (US-58), "EUR 31,2400": read by
//! the depots' importers, which give each to the price module with its
//! security, day and document.

/// One unit's price as a document prints it: "EUR 31,2400".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Price {
    pub currency: String,
    /// As an exact fraction: numerator and denominator.
    pub fraction: (i64, i64),
}

impl Price {
    /// The price "EUR 31,2400", its currency first.
    pub fn read(text: &str) -> Option<Price> {
        let [currency, number] = text.split_whitespace().collect::<Vec<_>>()[..] else {
            return None;
        };
        if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return None;
        }
        Some(Price {
            currency: currency.to_string(),
            fraction: decimal(number)?,
        })
    }
}

/// A number printed with a decimal comma, "1.091,000" or "24,9840", as an
/// exact fraction.
pub(super) fn decimal(text: &str) -> Option<(i64, i64)> {
    let (whole, fraction) = text.split_once(',')?;
    let whole: String = whole.chars().filter(|c| *c != '.').collect();
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let denominator = 10_i64.checked_pow(fraction.len() as u32)?;
    let numerator =
        whole.parse::<i64>().ok()?.checked_mul(denominator)? + fraction.parse::<i64>().ok()?;
    Some((numerator, denominator))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_is_read_with_its_currency_before_it() {
        let price = Some(Price {
            currency: "EUR".into(),
            fraction: (312_400, 10_000),
        });
        assert_eq!(Price::read("EUR 31,2400"), price);
        assert_eq!(Price::read("31,2400 EUR"), None);
        assert_eq!(Price::read("EUR"), None);
    }

    #[test]
    fn a_decimal_comma_is_read_as_an_exact_fraction() {
        assert_eq!(decimal("1.091,000"), Some((1_091_000, 1_000)));
        assert_eq!(decimal("31,2400"), Some((312_400, 10_000)));
        assert_eq!(decimal("66"), None);
        assert_eq!(decimal("-1,00"), None);
    }
}
