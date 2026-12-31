//! How much an answer holds. What is left out is always said.

use serde::Serialize;

/// The most bytes of one value.
pub(super) const CELL_BYTES: usize = 4 * 1024;
/// The most bytes of the values of one answer.
pub(super) const ANSWER_BYTES: usize = 100 * 1024;

/// The longest start of `text` of at most `max` bytes, and whether that is not all.
pub(super) fn cut(text: &mut String, max: usize) -> bool {
    if text.len() <= max {
        return false;
    }
    let end = (0..=max)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0);
    text.truncate(end);
    true
}

/// Whether `item` fits `ANSWER_BYTES` as JSON, after `used` bytes of it, which then count it.
pub(super) fn fits(item: &impl Serialize, used: &mut usize) -> bool {
    // Data with no JSON form cannot be sent either, so it counts as too large.
    let size = serde_json::to_string(item).map_or(ANSWER_BYTES + 1, |json| json.len());
    let fits = *used + size <= ANSWER_BYTES;
    if fits {
        *used += size;
    }
    fits
}

/// The first of `items` that fit `ANSWER_BYTES` as JSON, after `used` bytes of it, and
/// whether any was left out.
pub(super) fn fitting<T: Serialize>(items: Vec<T>, used: &mut usize) -> (Vec<T>, bool) {
    let total = items.len();
    let mut kept = Vec::new();
    for item in items {
        if !fits(&item, used) {
            break;
        }
        kept.push(item);
    }
    let left_out = kept.len() < total;
    (kept, left_out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_at_a_character_and_says_so() {
        let mut text = "añob".to_owned();
        assert!(cut(&mut text, 2));
        assert_eq!(text, "a");
        assert!(!cut(&mut text, 1));
    }

    #[test]
    fn keeps_what_fits_the_answer() {
        let mut used = ANSWER_BYTES - 10;
        let (kept, left_out) = fitting(vec!["abc", "def", "g"], &mut used);
        assert_eq!((kept, left_out), (vec!["abc", "def"], true));
    }
}
