// Fare conversions adapted for Viafold. See THIRD_PARTY.md and licenses/kernel.
//! Parse policy values with the same decimal and float rounding as the
//! original JSON reader. Prices and counts have different range rules.

use crate::RouteError;

/// Read a Java float back into the policy as a decimal double.
pub(super) fn float_to_r(f: f32) -> f64 {
    // Both Rust and JDK 19+ print a shortest round-tripping decimal here.
    format!("{f}").parse().unwrap_or(f64::from(f))
}

/// The fixed-point branch of jsonlite 2.0 with four decimal places.
/// Round the fraction separately, including half-to-even and carries.
/// Multiplying the original value first would move some ties.
fn fixed(x: f64) -> Option<f64> {
    if x == 0. {
        return Some(x);
    }
    let magnitude = x.abs();
    if !(magnitude > 1e-5 && magnitude < 2_147_483_647.) {
        return None;
    }
    let whole = magnitude.trunc();
    let fraction = ((magnitude - whole) * 10_000.).round_ties_even();
    // The numerator is an integer below 2^45, exactly representable in
    // f64. One rounded division gives the same double as parsing the text.
    let decimal = (whole * 10_000. + fraction) / 10_000.;
    Some(decimal.copysign(x))
}

/// The general-format branch, also used in out-of-range diagnostics.
fn general(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0. { "Inf".into() } else { "-Inf".into() };
    }
    let digits = (15f64.min(1f64.max(x.log10()) + 4.)).ceil() as usize;
    format!("{:.*e}", digits - 1, x)
}

/// The policy maps an unlimited count to -1. Jackson truncates decimals
/// toward zero after checking that the number is in the integer range.
pub(super) fn as_count(x: f64, name: &str) -> Result<i32, RouteError> {
    if x == f64::INFINITY {
        return Ok(-1);
    }
    if let Some(value) = fixed(x) {
        return Ok(value as i32);
    }
    let text = general(x);
    let value = text.parse::<f64>().unwrap_or(f64::NAN);
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) {
        return Err(RouteError::Invalid(format!(
            "{name} ({text}) is out of the range of a 32-bit integer"
        )));
    }
    Ok(value as i32)
}

/// Jackson first reads a double and then narrows it to a float.
pub(super) fn as_float(x: f64) -> f32 {
    fixed(x).unwrap_or_else(|| general(x).parse::<f64>().unwrap_or(f64::NAN)) as f32
}

/// Java Math.round(fare * 100.0f). The addition is exact in f64 for
/// floats in the range of i32. The cast saturates and maps NaN to zero.
pub(super) fn cents(f: f32) -> i32 {
    (f64::from(f * 100.0f32) + 0.5).floor() as i32
}

#[cfg(test)]
mod tests {
    use super::{as_count, as_float, cents, general};

    // Reconstruct the text of the previous fixed-point writer, with
    // explicit ties, carry and zero trimming independent of fixed().
    fn jsonlite_number(x: f64) -> String {
        if !(x.abs() > 1e-5 && x.abs() < 2_147_483_647.) {
            return general(x);
        }
        let sign = if x < 0. { "-" } else { "" };
        let mut whole = x.abs() as i32;
        let scaled = (x.abs() - f64::from(whole)) * 10_000.;
        let mut fraction = scaled as u32;
        let rest = scaled - f64::from(fraction);
        if rest > 0.5 || (rest == 0.5 && fraction & 1 == 1) {
            fraction += 1;
            if fraction == 10_000 {
                whole += 1;
                fraction = 0;
            }
        }
        if fraction == 0 {
            return format!("{sign}{whole}");
        }
        format!("{sign}{whole}.{fraction:04}")
            .trim_end_matches('0')
            .to_owned()
    }

    #[test]
    fn counts_keep_truncation_sentinels_and_range_checks() {
        for (x, expected) in [
            (0., 0),
            (1e-6, 0),
            (0.99994, 0),
            (0.99996, 1),
            (12.75, 12),
            (2_147_483_646.999_96, i32::MAX),
            (2_147_483_647., i32::MAX),
            (f64::INFINITY, -1),
        ] {
            assert_eq!(as_count(x, "allowance").unwrap(), expected);
        }
        for x in [2_147_483_648., f64::MAX, f64::NAN] {
            assert!(as_count(x, "allowance").is_err());
        }
    }

    fn compare(x: f64) {
        let expected = jsonlite_number(x).parse::<f64>().unwrap() as f32;
        let actual = as_float(x);
        assert_eq!(actual.to_bits(), expected.to_bits(), "price {x:?}");
        assert_eq!(cents(actual), cents(expected), "price {x:?}");
    }

    #[test]
    fn prices_match_the_serialized_policy_at_each_rounding_boundary() {
        for x in [
            -1.,
            -0.,
            0.,
            f64::MIN_POSITIVE,
            0.00001,
            0.00005,
            0.00495,
            0.005,
            2.495,
            2.49995,
            2.99995,
            21_474_836.47,
            2_147_483_647.,
            f64::from(f32::MAX),
            f64::MAX,
        ] {
            for y in [x.next_down(), x, x.next_up()] {
                compare(y);
            }
        }
        // Every possible fifth-decimal half in a unit interval, including
        // carries, and the adjacent doubles at several different magnitudes.
        for whole in [0., 1., 253., 65_535., 21_474_836., 2_147_483_646.] {
            for i in 0..10_000 {
                let x = whole + (f64::from(i) + 0.5) / 10_000.;
                for y in [x.next_down(), x, x.next_up()] {
                    compare(y);
                }
            }
        }
    }

    #[test]
    fn decimal_ties_round_to_even_before_conversion_to_cents() {
        for (x, expected) in [
            (0.03125, "0.0312"),
            (0.09375, "0.0938"),
            (0.99996, "1"),
            (1.004949, "1.0049"),
            (1.004951, "1.005"),
            (1.0, "1"),
        ] {
            assert_eq!(jsonlite_number(x), expected);
        }
        assert_eq!(cents(as_float(1.004949)), 100);
        assert_eq!(cents(as_float(1.004951)), 101);
    }
}
