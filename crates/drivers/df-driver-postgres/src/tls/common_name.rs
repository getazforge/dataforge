//! The subject common name of a certificate, which rustls does not expose. It reads only
//! certificates whose chain has already been verified.

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const OBJECT_IDENTIFIER: u8 = 0x06;
/// The explicit tag of `TBSCertificate.version`, which version 1 leaves out.
const VERSION: u8 = 0xa0;
/// `id-at-commonName`, 2.5.4.3.
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];

/// The first common name of the subject (RFC 5280, 4.1). `None` when there is none or it
/// is not ASCII or UTF-8 text.
pub(super) fn common_name(certificate: &[u8]) -> Option<&str> {
    let certificate = expect(&mut &*certificate, SEQUENCE)?;
    let mut fields = expect(&mut &*certificate, SEQUENCE)?;
    if fields.first() == Some(&VERSION) {
        element(&mut fields)?;
    }
    // Serial number, signature algorithm, issuer and validity.
    for _ in 0..4 {
        element(&mut fields)?;
    }
    let mut subject = expect(&mut fields, SEQUENCE)?;
    while !subject.is_empty() {
        let mut relative_name = expect(&mut subject, SET)?;
        while !relative_name.is_empty() {
            let mut attribute = expect(&mut relative_name, SEQUENCE)?;
            if expect(&mut attribute, OBJECT_IDENTIFIER)? == COMMON_NAME {
                let (_, value) = element(&mut attribute)?;
                return std::str::from_utf8(value).ok();
            }
        }
    }
    None
}

/// Takes the next DER element off `input`: its tag and its contents.
fn element<'a>(input: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
    let (&[tag, first], rest) = input.split_first_chunk()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let (digits, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
        let length = digits.iter().try_fold(0_usize, |length, &digit| {
            length.checked_mul(256)?.checked_add(usize::from(digit))
        })?;
        (length, rest)
    };
    let (contents, rest) = rest.split_at_checked(length)?;
    *input = rest;
    Some((tag, contents))
}

fn expect<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    element(input).and_then(|(found, contents)| (found == tag).then_some(contents))
}
