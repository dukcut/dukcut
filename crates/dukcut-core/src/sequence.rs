//! Numbered image sequences: an asset path whose file name holds `%d` or
//! `%04d` names the files `shot_0001.png`, `shot_0002.png`, ... that play
//! as frames of video, as FFmpeg's `image2` patterns do.

/// The file name of a sequence, split around its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    prefix: String,
    /// Digits the number is padded to with zeros; 0 for none.
    width: usize,
    suffix: String,
}

impl Pattern {
    /// The pattern in the file name `name`, when it has one: exactly one
    /// `%d`, or `%0Nd` with N from 1 to 9, and no other `%`.
    pub fn parse(name: &str) -> Option<Pattern> {
        let at = name.find('%')?;
        let rest = &name[at + 1..];
        let (width, after) = match rest.strip_prefix('0') {
            Some(padded) => {
                let digit = padded.chars().next().filter(|c| ('1'..='9').contains(c))?;
                (digit.to_digit(10)? as usize, &padded[1..])
            }
            None => (0, rest),
        };
        let suffix = after.strip_prefix('d')?;
        if suffix.contains('%') {
            return None;
        }
        Some(Pattern {
            prefix: name[..at].to_string(),
            width,
            suffix: suffix.to_string(),
        })
    }

    /// The name of file number `number`.
    pub fn name(&self, number: u64) -> String {
        format!(
            "{}{number:0width$}{}",
            self.prefix,
            self.suffix,
            width = self.width
        )
    }

    /// The number of the file called `name`, when the pattern names it
    /// (written exactly as [`Self::name`] writes it).
    pub fn number(&self, name: &str) -> Option<u64> {
        let digits = name
            .strip_prefix(&self.prefix)?
            .strip_suffix(&self.suffix)?;
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let number = digits.parse().ok()?;
        (self.name(number) == name).then_some(number)
    }
}

/// Whether the asset path `path` is an image sequence: its file name
/// holds a pattern.
pub fn is_sequence(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Pattern::parse(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_name_and_number_their_files() {
        let padded = Pattern::parse("shot_%04d.png").unwrap();
        assert_eq!(padded.name(7), "shot_0007.png");
        assert_eq!(padded.name(12345), "shot_12345.png");
        assert_eq!(padded.number("shot_0007.png"), Some(7));
        assert_eq!(padded.number("shot_12345.png"), Some(12345));
        // Another padding is another file.
        assert_eq!(padded.number("shot_07.png"), None);
        assert_eq!(padded.number("shot_0007.jpg"), None);
        assert_eq!(padded.number("shot_.png"), None);
        let plain = Pattern::parse("%d.exr").unwrap();
        assert_eq!(plain.number("10.exr"), Some(10));
        assert_eq!(plain.number("010.exr"), None);
        for name in [
            "shot.png",
            "100%.png",
            "%s.png",
            "%00d.png",
            "%d_%d.png",
            "%4d.png",
        ] {
            assert_eq!(Pattern::parse(name), None, "{name}");
        }
        assert!(is_sequence("frames/shot_%04d.png"));
        assert!(!is_sequence("frames_%04d/shot.png"));
    }
}
