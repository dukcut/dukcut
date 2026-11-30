//! Text styles: adding, setting and removing them.

use serde_json::{Map, Value};

use super::lookup::list;
use super::{EditError, merged};
use crate::project::{Project, TextStyle};

/// The fields a style holds, for hints.
const FIELDS: &str = "size, color, font, align, max_width, background, background_opacity, outline, outline_color, highlight_color, line_height, letter_spacing, shadow, digits, karaoke, animate";

fn unknown_style(project: &Project, id: &str) -> EditError {
    let known: Vec<&str> = project.styles.keys().map(String::as_str).collect();
    EditError::new(format!("no style named {id:?}")).hint(format!("styles: {}", list(&known)))
}

/// `add_style`.
pub(super) fn add_style(
    project: &mut Project,
    id: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    if id.trim().is_empty() {
        return Err(
            EditError::new("a style's id is empty").hint(r#"give it a name, such as "caption""#)
        );
    }
    if project.styles.contains_key(id) {
        return Err(EditError::new(format!("style {id:?} already exists"))
            .hint("pick another id, or change it with set_style"));
    }
    let style = merged(&TextStyle::default(), fields).map_err(|error| {
        EditError::new(format!("style {id}: {error}"))
            .hint(format!("a style holds any of {FIELDS}"))
    })?;
    project.styles.insert(id.to_string(), style);
    Ok(())
}

/// `set_style`.
pub(super) fn set_style(
    project: &mut Project,
    style: &str,
    fields: &Map<String, Value>,
) -> Result<(), EditError> {
    let target = project
        .styles
        .get(style)
        .ok_or_else(|| unknown_style(project, style))?;
    let changed = merged(target, fields).map_err(|error| {
        EditError::new(format!("style {style}: {error}"))
            .hint(format!("a style holds any of {FIELDS}"))
    })?;
    project.styles.insert(style.to_string(), changed);
    Ok(())
}

/// `remove_style`.
pub(super) fn remove_style(project: &mut Project, id: &str) -> Result<(), EditError> {
    let users: Vec<&str> = project
        .clips()
        .filter(|(_, clip)| {
            clip.text
                .as_ref()
                .is_some_and(|text| text.style.as_deref() == Some(id))
        })
        .map(|(_, clip)| clip.id.as_str())
        .collect();
    if let Some(first) = users.first() {
        // A caption style is used by every caption: name a few.
        const NAMED: usize = 5;
        let mut names = users[..users.len().min(NAMED)].join(", ");
        if users.len() > NAMED {
            names.push_str(&format!(" and {} more", users.len() - NAMED));
        }
        return Err(
            EditError::new(format!("style {id:?} is used by {names}")).hint(format!(
                r#"give those clips another style or none first: {{"op": "set", "clip": "{first}", "fields": {{"text.style": null}}}}, or with "track" for every clip of a track"#
            )),
        );
    }
    project
        .styles
        .remove(id)
        .ok_or_else(|| unknown_style(project, id))?;
    Ok(())
}
