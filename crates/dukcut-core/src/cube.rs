//! LUTs in the Adobe / Resolve `.cube` format, as text. Reading the file is
//! left to the caller; this only parses what it holds.

use std::hash::{DefaultHasher, Hash, Hasher};

/// The largest `LUT_3D_SIZE` the format allows.
pub const MAX_3D_SIZE: usize = 256;
/// The largest `LUT_1D_SIZE` the format allows.
pub const MAX_1D_SIZE: usize = 65_536;

/// A parsed `.cube` LUT on R'G'B'.
#[derive(Clone, PartialEq)]
pub struct Cube {
    pub title: Option<String>,
    /// A 3D LUT, or three 1D curves (one per channel) when false.
    pub three_d: bool,
    /// Entries along each axis.
    pub size: usize,
    /// The input values that map to the first and the last entry, per
    /// channel: `[min, max]`.
    pub domain: [[f32; 3]; 2],
    /// Output R'G'B'. For a 3D LUT `size³` entries with red changing
    /// fastest, then green, then blue; for a 1D LUT `size` entries.
    pub table: Vec<[f32; 3]>,
    /// A digest of the file's bytes, 32 hex digits: what it shows changes
    /// whenever this does.
    pub digest: String,
}

impl std::fmt::Debug for Cube {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cube")
            .field("title", &self.title)
            .field("three_d", &self.three_d)
            .field("size", &self.size)
            .field("domain", &self.domain)
            .field("digest", &self.digest)
            .finish()
    }
}

/// A 128-bit digest of `bytes` as 32 hex digits.
fn digest(bytes: &[u8]) -> String {
    let part = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, bytes).hash(&mut hasher);
        hasher.finish()
    };
    format!("{:016x}{:016x}", part(0), part(1))
}

impl Cube {
    /// Parses the contents of a `.cube` file. The error names the line.
    pub fn parse(bytes: &[u8]) -> Result<Cube, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not a text file".to_string())?;
        let mut title = None;
        let mut size_1d: Option<usize> = None;
        let mut size_3d: Option<usize> = None;
        let mut domain = [[0f32; 3], [1f32; 3]];
        let mut table: Vec<[f32; 3]> = Vec::new();
        let numbers = |words: &[&str], count: usize, line: usize| -> Result<Vec<f32>, String> {
            if words.len() != count {
                return Err(format!(
                    "line {line}: expected {count} numbers, found {}",
                    words.len()
                ));
            }
            words
                .iter()
                .map(|word| {
                    word.parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| format!("line {line}: {word:?} is not a number"))
                })
                .collect()
        };
        for (n, raw) in text.lines().enumerate() {
            let line = n + 1;
            let content = raw.split('#').next().unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }
            let mut words = content.split_whitespace();
            let first = words.next().expect("not empty");
            let rest: Vec<&str> = words.collect();
            let starts_number = first
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'));
            if starts_number {
                if size_1d.is_none() && size_3d.is_none() {
                    return Err(format!(
                        "line {line}: data before LUT_3D_SIZE or LUT_1D_SIZE"
                    ));
                }
                let mut all = vec![first];
                all.extend(&rest);
                let v = numbers(&all, 3, line)?;
                table.push([v[0], v[1], v[2]]);
                continue;
            }
            if !table.is_empty() {
                return Err(format!("line {line}: {first} after the data"));
            }
            let size = |rest: &[&str], max: usize| -> Result<usize, String> {
                match rest {
                    [value] => value
                        .parse::<usize>()
                        .ok()
                        .filter(|size| (2..=max).contains(size))
                        .ok_or_else(|| {
                            format!("line {line}: {first} must be a whole number from 2 to {max}")
                        }),
                    _ => Err(format!("line {line}: {first} takes one number")),
                }
            };
            match first {
                "TITLE" => {
                    let value = content["TITLE".len()..].trim().trim_matches('"');
                    title = Some(value.to_string());
                }
                "LUT_3D_SIZE" => size_3d = Some(size(&rest, MAX_3D_SIZE)?),
                "LUT_1D_SIZE" => size_1d = Some(size(&rest, MAX_1D_SIZE)?),
                "DOMAIN_MIN" | "DOMAIN_MAX" => {
                    let v = numbers(&rest, 3, line)?;
                    domain[usize::from(first == "DOMAIN_MAX")] = [v[0], v[1], v[2]];
                }
                "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => {
                    let v = numbers(&rest, 2, line)?;
                    domain = [[v[0]; 3], [v[1]; 3]];
                }
                other => {
                    return Err(format!("line {line}: unknown keyword {other}"));
                }
            }
        }
        let (three_d, size) = match (size_3d, size_1d) {
            (Some(_), Some(_)) => {
                return Err(
                    "it has both LUT_1D_SIZE and LUT_3D_SIZE (a shaper LUT), which is not supported"
                        .into(),
                );
            }
            (Some(size), None) => (true, size),
            (None, Some(size)) => (false, size),
            (None, None) => return Err("it has no LUT_3D_SIZE or LUT_1D_SIZE".into()),
        };
        let expected = if three_d { size * size * size } else { size };
        if table.len() != expected {
            return Err(format!(
                "it has {} entries, but a {} LUT of size {size} needs {expected}",
                table.len(),
                if three_d { "3D" } else { "1D" }
            ));
        }
        if (0..3).any(|c| domain[0][c] >= domain[1][c]) {
            return Err("DOMAIN_MIN must be below DOMAIN_MAX in every channel".into());
        }
        Ok(Cube {
            title,
            three_d,
            size,
            domain,
            table,
            digest: digest(bytes),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(size: usize) -> String {
        let mut text = format!("TITLE \"identity\"\n# a comment\nLUT_3D_SIZE {size}\n\n");
        let step = 1.0 / (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    text.push_str(&format!(
                        "{} {} {}\n",
                        r as f32 * step,
                        g as f32 * step,
                        b as f32 * step
                    ));
                }
            }
        }
        text
    }

    #[test]
    fn parses_a_3d_lut_with_its_title_and_red_fastest() {
        let cube = Cube::parse(identity(3).as_bytes()).unwrap();
        assert!(cube.three_d);
        assert_eq!(cube.size, 3);
        assert_eq!(cube.title.as_deref(), Some("identity"));
        assert_eq!(cube.table.len(), 27);
        assert_eq!(cube.table[1], [0.5, 0.0, 0.0]);
        assert_eq!(cube.table[3], [0.0, 0.5, 0.0]);
        assert_eq!(cube.table[9], [0.0, 0.0, 0.5]);
        assert_eq!(cube.domain, [[0.0; 3], [1.0; 3]]);
        assert_eq!(cube.digest.len(), 32);
    }

    #[test]
    fn parses_1d_luts_domains_and_input_ranges() {
        let cube = Cube::parse(
            b"LUT_1D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n1 1 1 # inverted\n0 0 0\n",
        )
        .unwrap();
        assert!(!cube.three_d);
        assert_eq!(cube.domain, [[0.0; 3], [2.0; 3]]);
        assert_eq!(cube.table, vec![[1.0; 3], [0.0; 3]]);
        let cube =
            Cube::parse(b"LUT_3D_INPUT_RANGE -0.5 1.5\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n")
                .unwrap();
        assert_eq!(cube.domain, [[-0.5; 3], [1.5; 3]]);
    }

    #[test]
    fn different_bytes_give_different_digests() {
        let a = Cube::parse(identity(2).as_bytes()).unwrap();
        let b = Cube::parse((identity(2) + "# edited\n").as_bytes()).unwrap();
        assert_ne!(a.digest, b.digest);
        assert_eq!(a.table, b.table);
    }

    #[test]
    fn malformed_files_say_what_is_wrong() {
        let error = |text: &str| Cube::parse(text.as_bytes()).unwrap_err();
        assert!(error("").contains("no LUT_3D_SIZE"));
        assert!(error("0 0 0\n").contains("line 1: data before"));
        assert!(error("LUT_3D_SIZE 2\n0 0 0\n").contains("has 1 entries"));
        assert!(error("LUT_3D_SIZE 1\n").contains("from 2 to 256"));
        assert!(error("LUT_3D_SIZE 2\n0 0\n").contains("line 2: expected 3 numbers"));
        assert!(error("LUT_1D_SIZE 2\n0 x 0\n1 1 1\n").contains("\"x\" is not a number"));
        assert!(error("LUT_1D_SIZE 2\nLUT_3D_SIZE 2\n").contains("shaper"));
        assert!(error("LUT_IN_VIDEO_RANGE\n").contains("unknown keyword LUT_IN_VIDEO_RANGE"));
        assert!(error("LUT_1D_SIZE 2\nDOMAIN_MIN 1 0 0\n0 0 0\n1 1 1\n").contains("DOMAIN_MIN"));
        assert!(error("LUT_1D_SIZE 2\n0 0 0\n1 1 1\nTITLE \"late\"\n").contains("after the data"));
        assert!(
            Cube::parse(&[0xff, 0xfe])
                .unwrap_err()
                .contains("not a text file")
        );
    }
}
