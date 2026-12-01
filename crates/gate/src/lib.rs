#[derive(Debug, PartialEq)]
pub struct Candidate {
    pub supplier: &'static str,
    pub currency: &'static str,
    pub minor: u64,
}

pub fn validate(frame: &[u8]) -> Option<Candidate> {
    if frame.len() > 64 {
        return None;
    }
    let mut fields = std::str::from_utf8(frame).ok()?.split('|');
    if fields.next()? != "v1" {
        return None;
    }
    let supplier = match fields.next()? {
        "V01" => "V01",
        "V02" => "V02",
        _ => return None,
    };
    let currency = match fields.next()? {
        "USD" => "USD",
        "KRW" => "KRW",
        _ => return None,
    };
    let digits = fields.next()?;
    if fields.next().is_some() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let minor = digits.parse().ok()?;
    Some(Candidate {
        supplier,
        currency,
        minor,
    })
}
