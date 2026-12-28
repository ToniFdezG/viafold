// Adapted for Viafold from Peabiru 0.1.10. See THIRD_PARTY.md and licenses/peabiru.
//! Java's number parsing as gtfs-lib uses it (`Integer.parseInt`,
//! `Double.parseDouble`), for reading values exactly as R5 reads them.

/// gtfs-lib's `Entity.INT_MISSING`: the value of an int field that could
/// not be read.
pub const INT_MISSING: i32 = i32::MIN;

/// Java `Integer.parseInt(s)`: an optional sign and ASCII digits, within
/// the `int` range. (Java also takes digits of other scripts, such as
/// Arabic-Indic digits; they are refused here.)
pub fn parse_int(s: &str) -> Option<i32> {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Split a GTFS clock like Java. Ignore trailing empty fields and
/// preserve signed, out-of-range parts for separate diagnostics.
pub(super) fn clock_parts(s: &str) -> Option<[i32; 3]> {
    let mut parts = s.trim_end_matches(':').split(':');
    let parsed = [
        parse_int(parts.next()?)?,
        parse_int(parts.next()?)?,
        parse_int(parts.next()?)?,
    ];
    parts.next().is_none().then_some(parsed)
}

/// Java `Double.parseDouble(s)`: leading and trailing characters up to
/// U+0020 are ignored; then an optional sign and `NaN`, `Infinity`, a
/// decimal number (`1`, `1.`, `.5`, `1e-3`) with an optional `f`, `F`,
/// `d` or `D` suffix, or a hexadecimal one (`0x1.8p3`).
pub fn parse_double(s: &str) -> Option<f64> {
    let s = s.trim_matches(|c: char| c <= ' ');
    let (neg, body) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let v = match body {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        _ => {
            let body = body.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(body);
            if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
                parse_hex(hex)?
            } else {
                parse_decimal(body)?
            }
        }
    };
    Some(if neg { -v } else { v })
}

/// `digits [. digits] [e [sign] digits]`, with digits on at least one side
/// of the point.
fn parse_decimal(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let int_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut n_digits = i - int_start;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        n_digits += i - frac_start;
    }
    if n_digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    s.parse().ok()
}

/// `hexdigits [. hexdigits] p [sign] digits`, the binary exponent being
/// required. Rounded through `f64` arithmetic, which is exact for up to 13
/// hexadecimal digits (Java rounds longer mantissas correctly; this may
/// not, in the last bit).
fn parse_hex(s: &str) -> Option<f64> {
    let (mant, exp) = s.split_once(['p', 'P'])?;
    let exp: i32 = {
        let d = exp.strip_prefix(['+', '-']).unwrap_or(exp);
        if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        exp.parse().unwrap_or(if exp.starts_with('-') {
            i32::MIN
        } else {
            i32::MAX
        })
    };
    let (int, frac) = mant.split_once('.').unwrap_or((mant, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut v = 0.0f64;
    for c in int.chars() {
        v = v * 16.0 + f64::from(c.to_digit(16)?);
    }
    let mut scale = 1.0f64;
    for c in frac.chars() {
        scale /= 16.0;
        v += f64::from(c.to_digit(16)?) * scale;
    }
    Some(v * 2f64.powi(exp))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_split_matches_independent_parts_and_discards_only_trailing_empty_fields() {
        let cases = [
            "",
            "00",
            "06",
            "24",
            "+60",
            "-1",
            " 7 ",
            "27",
            "x",
            "2147483648",
            "-2147483648",
            "00000000001",
        ];
        for h in cases {
            for m in cases {
                for s in cases {
                    for suffix in ["", ":", "::", ":0", "::3"] {
                        let clock = format!("{h}:{m}:{s}{suffix}");
                        let mut parts: Vec<_> = clock.split(':').collect();
                        while parts.last() == Some(&"") {
                            parts.pop();
                        }
                        let expected = match parts.as_slice() {
                            [h, m, s] => parse_int(h)
                                .zip(parse_int(m))
                                .zip(parse_int(s))
                                .map(|((h, m), s)| [h, m, s]),
                            _ => None,
                        };
                        assert_eq!(clock_parts(&clock), expected, "{clock}");
                    }
                }
            }
        }
    }
}
