//! Exact text for `numeric` values of any precision; no float or fixed-size decimal in
//! between, so `10849.60` stays `10849.60`.

use super::DecodeResult;

const POSITIVE: u16 = 0x0000;
const NEGATIVE: u16 = 0x4000;
const NAN: u16 = 0xC000;
const POSITIVE_INFINITY: u16 = 0xD000;
const NEGATIVE_INFINITY: u16 = 0xF000;

/// Binary layout: digit count, weight, sign and display scale (all 16-bit), then the
/// digits in base 10 000, most significant first. `weight` is the power of 10 000 of
/// the first digit.
pub(super) fn to_text(bytes: &[u8]) -> DecodeResult {
    let word = |i: usize| -> Result<u16, &'static str> {
        let pair = bytes
            .get(i * 2..i * 2 + 2)
            .ok_or("numeric value is truncated")?;
        Ok(u16::from_be_bytes([pair[0], pair[1]]))
    };
    let (count, weight, sign, scale) = (
        word(0)? as usize,
        word(1)? as i16,
        word(2)?,
        word(3)? as usize,
    );
    match sign {
        NAN => return Ok("NaN".into()),
        POSITIVE_INFINITY => return Ok("Infinity".into()),
        NEGATIVE_INFINITY => return Ok("-Infinity".into()),
        POSITIVE | NEGATIVE => {}
        _ => return Err("invalid numeric sign".into()),
    }
    let digits = (0..count)
        .map(|i| word(4 + i))
        .collect::<Result<Vec<_>, _>>()?;
    let digit_at = |power: i32| -> u16 {
        // The base-10 000 digit holding `power`; zero outside the stored digits.
        let index = i32::from(weight) - power;
        usize::try_from(index)
            .ok()
            .and_then(|i| digits.get(i))
            .copied()
            .unwrap_or(0)
    };

    let mut text = String::new();
    if sign == NEGATIVE {
        text.push('-');
    }
    let integer_groups: Vec<u16> = (0..=i32::from(weight).max(0)).rev().map(digit_at).collect();
    let mut integer = integer_groups
        .iter()
        .map(|g| format!("{g:04}"))
        .collect::<String>();
    integer = integer.trim_start_matches('0').to_owned();
    text.push_str(if integer.is_empty() { "0" } else { &integer });

    if scale > 0 {
        let fraction_groups = scale.div_ceil(4) as i32;
        let fraction: String = (1..=fraction_groups)
            .map(|p| format!("{:04}", digit_at(-p)))
            .collect();
        text.push('.');
        text.push_str(&fraction[..scale]);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(weight: i16, sign: u16, scale: u16, digits: &[u16]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for word in [digits.len() as u16, weight as u16, sign, scale]
            .iter()
            .chain(digits)
        {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn keeps_display_scale() {
        // 10849.60 = 1 0849 . 6000
        assert_eq!(
            to_text(&encode(1, POSITIVE, 2, &[1, 849, 6000])).unwrap(),
            "10849.60"
        );
    }

    #[test]
    fn handles_zero_negatives_and_small_fractions() {
        assert_eq!(to_text(&encode(0, POSITIVE, 0, &[])).unwrap(), "0");
        assert_eq!(to_text(&encode(0, POSITIVE, 2, &[])).unwrap(), "0.00");
        assert_eq!(
            to_text(&encode(-1, NEGATIVE, 5, &[12])).unwrap(),
            "-0.00120"
        );
        assert_eq!(to_text(&encode(2, POSITIVE, 0, &[5])).unwrap(), "500000000");
    }

    #[test]
    fn handles_special_values() {
        assert_eq!(to_text(&encode(0, NAN, 0, &[])).unwrap(), "NaN");
        assert_eq!(
            to_text(&encode(0, NEGATIVE_INFINITY, 0, &[])).unwrap(),
            "-Infinity"
        );
    }
}
