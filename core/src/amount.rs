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
    let cleaned: String = text.trim().chars().filter(|c| *c != ',' && *c != '_' && !c.is_whitespace()).collect();
    if cleaned.is_empty() || cleaned.starts_with('-') {
        return None;
    }

    let (whole, frac) = match cleaned.split_once('.') {
        Some((w, f)) => (w, f),
        None => (cleaned.as_str(), ""),
    };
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
}
