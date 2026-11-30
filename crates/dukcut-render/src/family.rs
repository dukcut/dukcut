//! Fonts named by family, weight and style (`"Inter Bold"`, `"Inter 600
//! Italic"`, `"DejaVu Sans Mono"`), as people write them, rather than by
//! file: found among a project's own fonts first, then the installed ones.
//!
//! A name is read as the longest family name that exists, then the words
//! after it as weight, style and stretch; a PostScript name (`Inter-Bold`)
//! names one face. The face drawn is the nearest by the CSS font matching
//! rules (`fontdb::Database::query`), and what could not be had is said.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use fontdb::{Database, Stretch, Style, Weight};
use read_fonts::FontRef;
use read_fonts::types::Tag;

/// One face of a font file.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    /// Its weight and slope in words, such as `Semi Bold Italic`.
    pub style: String,
    pub weight: u16,
    pub italic: bool,
    /// Wider or narrower than normal, such as `Condensed`; `None` when normal.
    pub stretch: Option<String>,
    pub post_script_name: String,
    pub path: PathBuf,
    /// Its place in a font collection (`.ttc`); 0 in other files.
    pub index: u32,
    /// Whether it is a variable font (a `fvar` table). Only its default
    /// instance is drawn.
    pub variable: bool,
    /// Whether it is one of the project's fonts rather than an installed one.
    pub project: bool,
}

/// What a name asks for, read from its words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub weight: Option<u16>,
    pub italic: bool,
    pub stretch: Option<Stretch>,
}

/// The face a name finds.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub face: Face,
    pub wanted: Wanted,
    /// What was asked for and this face does not have, in words (`weight
    /// 600`, `italic`); empty when it is what was asked for.
    pub missing: Vec<String>,
}

/// How a name was looked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    Found(Found),
    /// No family of that name, or words after it that are not a weight,
    /// style or stretch. `similar` are the closest family names there are.
    NotFound {
        similar: Vec<String>,
    },
}

/// Looks for the face `query` names: among the fonts in `dirs` (folders
/// or files, the project's), else among the installed ones. A family of
/// the project's is matched only among the project's faces. Lists the
/// installed fonts only when the project's do not have the family.
pub fn find(query: &str, dirs: &[PathBuf]) -> Lookup {
    type Key = (String, Stamp);
    static FOUND: OnceLock<Mutex<HashMap<Key, Lookup>>> = OnceLock::new();
    let key = (query.to_string(), stamp(dirs));
    let cache = FOUND.get_or_init(Default::default);
    if let Some(known) = cache.lock().unwrap().get(&key) {
        return known.clone();
    }
    let project = project(dirs);
    let lookup = match lookup(&project, query, true) {
        Some(found) => Lookup::Found(found),
        None => match lookup(crate::font::system(), query, false) {
            Some(found) => Lookup::Found(found),
            None => {
                let mut names = families(&project);
                names.extend(families(crate::font::system()));
                Lookup::NotFound {
                    similar: similar(query, &names),
                }
            }
        },
    };
    cache.lock().unwrap().insert(key, lookup.clone());
    lookup
}

/// Every face of the project's fonts in `dirs`, then of the installed
/// ones, each sorted by family, stretch, weight and slope.
pub fn list(dirs: &[PathBuf]) -> Vec<Face> {
    let mut faces: Vec<Face> = Vec::new();
    for (database, own) in [(&*project(dirs), true), (crate::font::system(), false)] {
        let mut these: Vec<Face> = database
            .faces()
            .filter_map(|info| describe(database, info, own))
            .collect();
        these.sort_by(|a, b| {
            (
                a.family.to_lowercase(),
                &a.stretch,
                a.weight,
                a.italic,
                &a.path,
                a.index,
            )
                .cmp(&(
                    b.family.to_lowercase(),
                    &b.stretch,
                    b.weight,
                    b.italic,
                    &b.path,
                    b.index,
                ))
        });
        faces.extend(these);
    }
    faces
}

/// Folders and files of fonts, each with when it last changed (a folder
/// changes when a file is added to or removed from it).
type Stamp = Vec<(PathBuf, Option<std::time::SystemTime>)>;

fn stamp(dirs: &[PathBuf]) -> Stamp {
    dirs.iter()
        .map(|dir| {
            let changed = std::fs::metadata(dir).and_then(|m| m.modified()).ok();
            (dir.clone(), changed)
        })
        .collect()
}

/// The fonts in `dirs`, each folder searched with its subfolders, read
/// again only when one of them has changed.
fn project(dirs: &[PathBuf]) -> Arc<Database> {
    static PROJECTS: OnceLock<Mutex<HashMap<Stamp, Arc<Database>>>> = OnceLock::new();
    let projects = PROJECTS.get_or_init(Default::default);
    let key = stamp(dirs);
    if let Some(known) = projects.lock().unwrap().get(&key) {
        return known.clone();
    }
    let mut database = Database::new();
    for dir in dirs {
        if dir.is_dir() {
            database.load_fonts_dir(dir);
        } else if dir.is_file() {
            let _ = database.load_font_file(dir);
        }
    }
    let database = Arc::new(database);
    projects.lock().unwrap().insert(key, database.clone());
    database
}

/// Lowercase, `-` and `_` as spaces, one space between words.
fn normal(text: &str) -> String {
    text.to_lowercase()
        .replace(['-', '_'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn families(database: &Database) -> Vec<String> {
    let mut names: Vec<String> = database
        .faces()
        .flat_map(|info| info.families.iter().map(|(name, _)| name.clone()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The face `query` names in `database`, if it has that family (or a face
/// of that PostScript name).
fn lookup(database: &Database, query: &str, own: bool) -> Option<Found> {
    let wanted_ps = query.trim().to_lowercase();
    if let Some(info) = database.faces().find(|info| {
        !info.post_script_name.is_empty() && info.post_script_name.to_lowercase() == wanted_ps
    }) {
        let face = describe(database, info, own)?;
        return Some(Found {
            face,
            wanted: Wanted::default(),
            missing: Vec::new(),
        });
    }
    let words: Vec<String> = normal(query).split(' ').map(str::to_string).collect();
    // The family names there are, by their normal form.
    let mut names: HashMap<String, String> = HashMap::new();
    for info in database.faces() {
        for (name, _) in &info.families {
            names.entry(normal(name)).or_insert_with(|| name.clone());
        }
    }
    // The longest run of first words that is a family, the rest a style.
    let (family, wanted) = (1..=words.len()).rev().find_map(|count| {
        let family = names.get(&words[..count].join(" "))?;
        let wanted = parse_style(&words[count..])?;
        Some((family.clone(), wanted))
    })?;
    let id = database.query(&fontdb::Query {
        families: &[fontdb::Family::Name(&family)],
        weight: Weight(wanted.weight.unwrap_or(400)),
        stretch: wanted.stretch.unwrap_or(Stretch::Normal),
        style: match wanted.italic {
            true => Style::Italic,
            false => Style::Normal,
        },
    })?;
    let info = database.face(id)?;
    let face = describe(database, info, own)?;
    let mut missing = Vec::new();
    if let Some(weight) = wanted.weight
        && weight != face.weight
    {
        missing.push(format!("weight {weight} ({})", weight_name(weight)));
    }
    if wanted.italic && !face.italic {
        missing.push("italic".to_string());
    }
    if let Some(stretch) = wanted.stretch
        && stretch != info.stretch
    {
        missing.push(stretch_name(stretch).to_lowercase());
    }
    Some(Found {
        face,
        wanted,
        missing,
    })
}

/// Reads the words after a family name as weight, slope and stretch;
/// `None` when one of them is none of these.
pub fn parse_style(words: &[String]) -> Option<Wanted> {
    let mut wanted = Wanted::default();
    let mut at = 0;
    while at < words.len() {
        let word = words[at].as_str();
        // "extra bold", "semi condensed": two words for one.
        let joined = match (word, words.get(at + 1)) {
            ("extra" | "ultra" | "semi" | "demi", Some(next)) => Some(format!("{word}{next}")),
            _ => None,
        };
        let (token, used) = match &joined {
            Some(joined) if style_word(joined, &mut Wanted::default()) => (joined.as_str(), 2),
            _ => (word, 1),
        };
        if !style_word(token, &mut wanted) {
            return None;
        }
        at += used;
    }
    Some(wanted)
}

/// Sets what `word` asks for in `wanted`; false when it is not a style word.
fn style_word(word: &str, wanted: &mut Wanted) -> bool {
    let weight = match word {
        "thin" | "hairline" => Some(100),
        "extralight" | "ultralight" => Some(200),
        "light" => Some(300),
        "regular" | "normal" | "book" | "roman" => Some(400),
        "medium" => Some(500),
        "semibold" | "demibold" | "demi" => Some(600),
        "bold" => Some(700),
        "extrabold" | "ultrabold" => Some(800),
        "black" | "heavy" => Some(900),
        "extrablack" | "ultrablack" => Some(950),
        number => number
            .parse::<u16>()
            .ok()
            .filter(|n| (1..=1000).contains(n)),
    };
    if let Some(weight) = weight {
        wanted.weight = Some(weight);
        return true;
    }
    let stretch = match word {
        "ultracondensed" => Stretch::UltraCondensed,
        "extracondensed" => Stretch::ExtraCondensed,
        "condensed" => Stretch::Condensed,
        "semicondensed" => Stretch::SemiCondensed,
        "semiexpanded" => Stretch::SemiExpanded,
        "expanded" => Stretch::Expanded,
        "extraexpanded" => Stretch::ExtraExpanded,
        "ultraexpanded" => Stretch::UltraExpanded,
        "italic" | "oblique" => {
            wanted.italic = true;
            return true;
        }
        _ => return false,
    };
    wanted.stretch = Some(stretch);
    true
}

fn weight_name(weight: u16) -> &'static str {
    match weight {
        0..=149 => "Thin",
        150..=249 => "Extra Light",
        250..=349 => "Light",
        350..=449 => "Regular",
        450..=549 => "Medium",
        550..=649 => "Semi Bold",
        650..=749 => "Bold",
        750..=849 => "Extra Bold",
        _ => "Black",
    }
}

fn stretch_name(stretch: Stretch) -> &'static str {
    match stretch {
        Stretch::UltraCondensed => "Ultra Condensed",
        Stretch::ExtraCondensed => "Extra Condensed",
        Stretch::Condensed => "Condensed",
        Stretch::SemiCondensed => "Semi Condensed",
        Stretch::Normal => "Normal",
        Stretch::SemiExpanded => "Semi Expanded",
        Stretch::Expanded => "Expanded",
        Stretch::ExtraExpanded => "Extra Expanded",
        Stretch::UltraExpanded => "Ultra Expanded",
    }
}

fn describe(database: &Database, info: &fontdb::FaceInfo, own: bool) -> Option<Face> {
    let path = match &info.source {
        fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => path.clone(),
        fontdb::Source::Binary(_) => PathBuf::new(),
    };
    let variable = database
        .with_face_data(info.id, |data, index| {
            FontRef::from_index(data, index)
                .is_ok_and(|font| font.table_data(Tag::new(b"fvar")).is_some())
        })
        .unwrap_or(false);
    let italic = info.style != Style::Normal;
    let weight = weight_name(info.weight.0);
    let style = match (weight, info.style) {
        (_, Style::Normal) => weight.to_string(),
        ("Regular", Style::Italic) => "Italic".to_string(),
        ("Regular", Style::Oblique) => "Oblique".to_string(),
        (_, Style::Italic) => format!("{weight} Italic"),
        (_, Style::Oblique) => format!("{weight} Oblique"),
    };
    Some(Face {
        family: info.families.first()?.0.clone(),
        style,
        weight: info.weight.0,
        italic,
        stretch: (info.stretch != Stretch::Normal).then(|| stretch_name(info.stretch).to_string()),
        post_script_name: info.post_script_name.clone(),
        path,
        index: info.index,
        variable,
        project: own,
    })
}

/// The family names closest to `query`: those that start with its first
/// word, and those a few letters away from its first words; at most five.
fn similar(query: &str, names: &[String]) -> Vec<String> {
    let query = normal(query);
    let words: Vec<&str> = query.split(' ').collect();
    let mut scored: Vec<(usize, String)> = names
        .iter()
        .filter_map(|name| {
            let target = normal(name);
            let distance = (1..=words.len())
                .map(|count| distance(&words[..count].join(" "), &target))
                .min()?;
            let close = distance <= (target.chars().count() / 3).max(2);
            let prefix = target.starts_with(words[0]) && !words[0].is_empty();
            (close || prefix).then(|| (if close { distance } else { 50 }, name.clone()))
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(5).map(|(_, name)| name).collect()
}

/// Edit distance between `a` and `b`, in characters.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let next = (previous + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            previous = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database of faces that exist only by name.
    fn fake(faces: &[(&str, &str, u16, Style, Stretch)]) -> Database {
        let mut database = Database::new();
        for (index, &(family, ps, weight, style, stretch)) in faces.iter().enumerate() {
            database.push_face_info(fontdb::FaceInfo {
                id: fontdb::ID::dummy(),
                source: fontdb::Source::File(PathBuf::from(format!("/f/{ps}.ttf"))),
                index: index as u32,
                families: vec![(family.to_string(), fontdb::Language::English_UnitedStates)],
                post_script_name: ps.to_string(),
                style,
                weight: Weight(weight),
                stretch,
                monospaced: false,
            });
        }
        database
    }

    fn sample() -> Database {
        use Stretch::{Condensed, Normal as N};
        use Style::{Italic, Normal};
        fake(&[
            ("Inter", "Inter-Regular", 400, Normal, N),
            ("Inter", "Inter-Bold", 700, Normal, N),
            ("Inter", "Inter-SemiBold", 600, Normal, N),
            ("Inter", "Inter-Italic", 400, Italic, N),
            ("Inter", "Inter-SemiBoldItalic", 600, Italic, N),
            ("Inter Display", "InterDisplay-Black", 900, Normal, N),
            ("DejaVu Sans", "DejaVuSans", 400, Normal, N),
            ("DejaVu Sans", "DejaVuSans-Bold", 700, Normal, N),
            ("DejaVu Sans Mono", "DejaVuSansMono", 400, Normal, N),
            ("Montserrat", "Montserrat-ExtraBold", 800, Normal, N),
            ("Roboto", "Roboto-Condensed", 400, Normal, Condensed),
        ])
    }

    /// The PostScript name of the face `query` finds and what it lacks.
    fn pick(query: &str) -> Option<(String, Vec<String>)> {
        lookup(&sample(), query, false).map(|found| (found.face.post_script_name, found.missing))
    }

    #[test]
    fn names_are_read_longest_family_first_then_weight_and_style() {
        let exact: &[(&str, &str)] = &[
            ("Inter", "Inter-Regular"),
            ("inter", "Inter-Regular"),
            ("Inter Bold", "Inter-Bold"),
            ("INTER  bold", "Inter-Bold"),
            ("Inter 700", "Inter-Bold"),
            ("Inter 600", "Inter-SemiBold"),
            ("Inter Semi Bold", "Inter-SemiBold"),
            ("Inter SemiBold", "Inter-SemiBold"),
            ("Inter Semi-Bold", "Inter-SemiBold"),
            ("Inter Semi Bold Italic", "Inter-SemiBoldItalic"),
            ("Inter Italic", "Inter-Italic"),
            ("Inter Regular", "Inter-Regular"),
            ("Inter Display Black", "InterDisplay-Black"),
            ("Inter Display", "InterDisplay-Black"),
            ("DejaVu Sans Mono", "DejaVuSansMono"),
            ("DejaVu Sans Bold", "DejaVuSans-Bold"),
            ("Montserrat ExtraBold", "Montserrat-ExtraBold"),
            ("Montserrat Extra Bold", "Montserrat-ExtraBold"),
            ("Montserrat 800", "Montserrat-ExtraBold"),
            ("Inter-Bold", "Inter-Bold"),
            ("inter-semibolditalic", "Inter-SemiBoldItalic"),
            ("Roboto Condensed", "Roboto-Condensed"),
        ];
        for (query, ps) in exact {
            assert_eq!(pick(query), Some((ps.to_string(), vec![])), "{query}");
        }
    }

    #[test]
    fn a_missing_weight_or_style_takes_the_nearest_and_says_so() {
        // CSS: above 500, heavier first.
        assert_eq!(
            pick("Inter 650"),
            Some(("Inter-Bold".into(), vec!["weight 650 (Bold)".into()]))
        );
        assert_eq!(
            pick("Inter Black"),
            Some(("Inter-Bold".into(), vec!["weight 900 (Black)".into()]))
        );
        assert_eq!(
            pick("DejaVu Sans Mono Bold"),
            Some(("DejaVuSansMono".into(), vec!["weight 700 (Bold)".into()]))
        );
        assert_eq!(
            pick("DejaVu Sans Italic"),
            Some(("DejaVuSans".into(), vec!["italic".into()]))
        );
        assert_eq!(
            pick("Montserrat"),
            Some(("Montserrat-ExtraBold".into(), vec![])),
            "no weight asked: any is fine"
        );
    }

    #[test]
    fn unknown_families_and_words_are_not_found_and_close_names_are_offered() {
        for query in ["Interr", "Inter Wide Bold", "Helvetica", "Inter 1200", ""] {
            assert_eq!(pick(query), None, "{query}");
        }
        let names = families(&sample());
        assert_eq!(similar("Interr Bold", &names)[0], "Inter");
        assert_eq!(similar("DejaVu Sanz", &names)[0], "DejaVu Sans");
        assert!(similar("Montsera", &names).contains(&"Montserrat".to_string()));
        assert!(similar("Zapfino", &names).is_empty());
    }
}
