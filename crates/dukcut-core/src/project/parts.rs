//! Where the styled parts (`words`) of a text are in the text as drawn,
//! with its number written in.

use std::ops::Range;

use super::number::PLACEHOLDER;
use super::text::Text;

impl Text {
    /// The text as drawn with its number written `number` and where each
    /// of its words is in it: [`Text::word_ranges`], moved by the number
    /// where it is written before a word and grown by it where a word
    /// says `{#}`. Without a number, [`Text::shown`] and its word ranges.
    /// `Err` holds the index of the first word that is not in the text.
    pub fn drawn_words(&self, number: Option<&str>) -> Result<(String, Vec<Range<usize>>), usize> {
        let ranges = self.word_ranges()?;
        let shown = self.shown();
        let Some(number) = number.filter(|_| self.number.is_some()) else {
            return Ok((shown.into_owned(), ranges));
        };
        let places: Vec<usize> = shown.match_indices(PLACEHOLDER).map(|(at, _)| at).collect();
        // Bytes the number adds (or takes) where it replaces `{#}`.
        let grow = number.len() as isize - PLACEHOLDER.len() as isize;
        let moved = |at: usize| {
            let before = places
                .iter()
                .filter(|&&place| place + PLACEHOLDER.len() <= at)
                .count() as isize;
            (at as isize + before * grow) as usize
        };
        let drawn = shown.replace(PLACEHOLDER, number);
        let ranges = ranges
            .into_iter()
            .map(|range| moved(range.start)..moved(range.end))
            .collect();
        Ok((drawn, ranges))
    }

    /// The index of the first word that holds part of a `{#}` but not all
    /// of it, so it could not take the number's place.
    pub fn word_cutting_number(&self) -> Option<usize> {
        let ranges = self.word_ranges().ok()?;
        let shown = self.shown();
        let places: Vec<Range<usize>> = shown
            .match_indices(PLACEHOLDER)
            .map(|(at, _)| at..at + PLACEHOLDER.len())
            .collect();
        ranges.iter().position(|range| {
            places.iter().any(|place| {
                let overlaps = range.start < place.end && place.start < range.end;
                let holds = range.start <= place.start && place.end <= range.end;
                overlaps && !holds
            })
        })
    }

    /// Whether any of its words has a font of its own.
    pub fn has_word_fonts(&self) -> bool {
        self.words.iter().any(|word| word.font.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(json: &str) -> Text {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn words_follow_the_number_written_into_the_text() {
        let sale = text(
            r#"{"content": "Save {#}% on {#} items", "number": {"value": 5},
                "words": [{"text": "{#}%"}, {"text": "items"}]}"#,
        );
        let (drawn, ranges) = sale.drawn_words(Some("1,250")).unwrap();
        assert_eq!(drawn, "Save 1,250% on 1,250 items");
        assert_eq!(&drawn[ranges[0].clone()], "1,250%");
        assert_eq!(&drawn[ranges[1].clone()], "items");
        // Shorter than `{#}` too.
        let (drawn, ranges) = sale.drawn_words(Some("7")).unwrap();
        assert_eq!(&drawn[ranges[0].clone()], "7%");
        assert_eq!(&drawn[ranges[1].clone()], "items");
        // Without a number, the text as written.
        let plain = text(r#"{"content": "a b", "words": [{"text": "b"}]}"#);
        assert_eq!(
            plain.drawn_words(Some("9")).unwrap(),
            ("a b".into(), vec![2..3])
        );
        assert_eq!(sale.word_cutting_number(), None);
        let cut =
            text(r#"{"content": "x {#}", "number": {"value": 1}, "words": [{"text": "x {"}]}"#);
        assert_eq!(cut.word_cutting_number(), Some(0));
    }

    #[test]
    fn a_word_without_a_font_describes_itself_as_it_always_has() {
        let word = |json: &str| -> super::super::text::Word { serde_json::from_str(json).unwrap() };
        // Render cache keys are made of this.
        assert_eq!(
            format!("{:?}", word(r#"{"text": "a"}"#)),
            r#"Word { text: "a", start: None, end: None, color: None, size: 1.0, background: None }"#
        );
        assert!(
            format!("{:?}", word(r#"{"text": "a", "font": "Inter Black"}"#))
                .ends_with(r#"background: None, font: "Inter Black" }"#)
        );
    }
}
