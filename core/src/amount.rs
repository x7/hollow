pub const UNIT: u64 = 1_000_000_000_000;
pub const DECIMALS: usize = 12;

pub fn format(amount: u64) -> String {
    let whole = amount / UNIT;
    let frac = amount % UNIT;
    if frac == 0 {
        return group(whole);
    }

    let digits = format!("{frac:012}");

    format!("{}.{}", group(whole), digits.trim_end_matches('0'))
}

pub fn format_short(amount: u64, places: usize) -> String {
    let whole = amount / UNIT;
    let frac = format!("{:012}", amount % UNIT);
    let cut = &frac[..places.min(DECIMALS)];
    if cut.is_empty() {
        return group(whole);
    }

    format!("{}.{}", group(whole), cut)
}

pub fn group(value: u64) -> String {
    let raw = value.to_string();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (idx, ch) in raw.chars().enumerate() {
        if idx > 0 && (raw.len() - idx) % 3 == 0 {
            out.push(',');
        }

        out.push(ch);
    }

    out
}

pub fn parse(text: &str) -> Option<u64> {
    let cleaned: String = text.chars().filter(|c| *c != '_' && !c.is_whitespace()).collect();
    if cleaned.is_empty() || cleaned.starts_with('-') {
        return None;
    }

    let (whole, frac) = split(&cleaned)?;
    if frac.len() > DECIMALS || frac.contains('.') {
        return None;
    }

    let all_digits = whole.chars().chain(frac.chars()).all(|c| c.is_ascii_digit());
    if !all_digits || (whole.is_empty() && frac.is_empty()) {
        return None;
    }

    let whole_value: u64 = match whole.is_empty() {
        true => 0,
        false => whole.parse().ok()?,
    };
    let padded = format!("{frac:0<12}");
    let frac_value: u64 = padded.parse().ok()?;

    whole_value.checked_mul(UNIT)?.checked_add(frac_value)
}

// Many countries write 0.5 as 0,5, so a comma is only skipped where it clearly groups thousands.
// "1,234" could mean either, and guessing wrong would send a thousand times too much, so it isn't accepted.
fn split(text: &str) -> Option<(String, &str)> {
    if let Some((whole, frac)) = text.split_once('.') {
        return Some((ungroup(whole)?, frac));
    }

    match text.split_once(',') {
        None => Some((text.to_string(), "")),
        Some((_, rest)) if rest.contains(',') => Some((ungroup(text)?, "")),
        Some(_) if ungroup(text).is_some() => None,
        Some((whole, frac)) => Some((whole.to_string(), frac)),
    }
}

fn ungroup(whole: &str) -> Option<String> {
    let mut groups = whole.split(',');
    let first = groups.next()?;
    let mut rest = groups.peekable();
    let grouped = rest.peek().is_some();
    if grouped && (first.is_empty() || first.len() > 3 || first.starts_with('0') || rest.any(|g| g.len() != 3)) {
        return None;
    }

    Some(whole.replace(',', ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        assert_eq!(parse("1"), Some(UNIT));
        assert_eq!(parse("0.000000000001"), Some(1));
        assert_eq!(parse(".5"), Some(UNIT / 2));
        assert_eq!(parse("1,234.5"), Some(1234 * UNIT + UNIT / 2));
        assert_eq!(parse("0.0000000000001"), None);
        assert_eq!(parse("abc"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("-1"), None);
        assert_eq!(parse("1.2.3"), None);
        assert_eq!(format(1234 * UNIT + UNIT / 2), "1,234.5");
        assert_eq!(format(1), "0.000000000001");
        assert_eq!(format_short(1_234_567_890_123, 4), "1.2345");
    }

    #[test]
    fn comma_decimals_are_not_thousands() {
        assert_eq!(parse("0,5"), Some(UNIT / 2));
        assert_eq!(parse("1,50"), Some(UNIT + UNIT / 2));
        assert_eq!(parse("0,125"), Some(UNIT / 8));
        assert_eq!(parse("1 234,5"), Some(1234 * UNIT + UNIT / 2));
        assert_eq!(parse("0,000000000001"), Some(1));
        assert_eq!(parse("1,234,567"), Some(1_234_567 * UNIT));
        assert_eq!(parse("12,345.678"), Some(12_345 * UNIT + 678 * UNIT / 1000));
        for unclear in ["1,234", "1.234,5", "1,23.4", "0,5,5", "1234,567.8", ",", ",,5"] {
            assert_eq!(parse(unclear), None, "{unclear}");
        }

        for amount in [1, UNIT, 999 * UNIT + 1, 1234 * UNIT + UNIT / 2, 1_234_567 * UNIT, u64::MAX] {
            assert_eq!(parse(&format(amount).replace(',', "")), Some(amount));
        }
    }
}
