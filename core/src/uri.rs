use crate::amount;

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    pub address: String,
    pub amount: Option<u64>,
    pub label: String,
    pub description: String,
}

pub fn parse(text: &str) -> Request {
    let text = text.trim();
    let body = match text.split_once(':') {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("monero") => rest.trim_start_matches("//"),
        _ => return Request { address: text.to_string(), ..Default::default() },
    };
    let (address, query) = body.split_once('?').unwrap_or((body, ""));
    let mut req = Request { address: address.to_string(), ..Default::default() };
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode(value);
        match key {
            "tx_amount" => req.amount = amount::parse(&value),
            "recipient_name" => req.label = value,
            "tx_description" => req.description = value,
            _ => {}
        }
    }

    req
}

pub fn build(address: &str, amount_value: Option<u64>) -> String {
    match amount_value.filter(|a| *a > 0) {
        Some(a) => format!("monero:{address}?tx_amount={}", amount::format(a).replace(',', "")),
        None => format!("monero:{address}"),
    }
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        let hex = bytes.get(idx + 1..idx + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[idx], hex) {
            (b'%', Some(value)) => {
                out.push(value);
                idx += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                idx += 1;
            }
            (byte, _) => {
                out.push(byte);
                idx += 1;
            }
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uri() {
        let req = parse("monero:888tNkZ?tx_amount=1.5&recipient_name=Bob%20Smith&tx_description=rent");
        assert_eq!(req.address, "888tNkZ");
        assert_eq!(req.amount, Some(1_500_000_000_000));
        assert_eq!(req.label, "Bob Smith");
        assert_eq!(req.description, "rent");
        assert_eq!(parse(" 888tNkZ ").address, "888tNkZ");
        assert_eq!(build("888", Some(1_500_000_000_000)), "monero:888?tx_amount=1.5");
    }
}
