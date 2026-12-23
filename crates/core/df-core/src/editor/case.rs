//! Toggle Case.

use super::Buffer;

impl Buffer {
    /// Upper-cases the selected text, or lower-cases it when it has no lower-case
    /// letter left. Carets without a selection are left alone.
    pub fn toggle_case(&mut self) {
        let selected: Vec<_> = self
            .selections
            .iter()
            .filter(|selection| !selection.is_empty())
            .cloned()
            .collect();
        let upper = selected
            .iter()
            .any(|range| self.text[range.clone()].chars().any(char::is_lowercase));
        let edits = selected
            .into_iter()
            .map(|range| {
                let text = &self.text[range.clone()];
                let toggled = if upper {
                    text.to_uppercase()
                } else {
                    text.to_lowercase()
                };
                (range, toggled)
            })
            .collect();
        self.apply(edits);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{buffer, marked};

    #[test]
    fn toggles_the_case_of_the_selection() {
        /// Buffer before and after.
        type Case<'a> = (&'a str, &'a str);
        let cases: &[Case] = &[
            ("|", "|"),
            ("ab|c", "ab|c"),
            ("[select 2 as b;]", "[SELECT 2 AS B;]"),
            ("[SELECT] x", "[select] x"),
            ("[Select]", "[SELECT]"),
            ("a [b\nC] d", "a [B\nC] d"),
            ("[123]", "[123]"),
            // The selection follows text that changes length.
            ("[straße] x", "[STRASSE] x"),
            // Several selections agree on one direction.
            ("[AB] [cd]", "[AB] [CD]"),
        ];
        for &(before, after) in cases {
            let mut buffer = buffer(before);
            buffer.toggle_case();
            assert_eq!(marked(&buffer), after, "{before:?}");
        }
    }
}
