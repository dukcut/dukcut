//! Fills the placeholders of a project template with values.
//!
//! A template is any JSON document in which strings may hold `{{name}}`
//! placeholders. A string that is nothing but one placeholder takes the
//! value as it is (a number stays a number); inside longer text the value is
//! written out. `{{item.title}}` and `{{rows.0}}` reach into objects and
//! lists. An optional top-level `"$vars"` object declares the variables, so
//! that a misspelt name is an error and some may have a default:
//!
//! ```json
//! {"$vars": {"title": {"description": "Shown first"}, "hold": {"default": 3}},
//!  "tracks": [{"id": "v", "kind": "video", "clips": [
//!     {"id": "t", "text": {"content": "{{title}}"}, "start": 0, "duration": "{{hold}}"}]}]}
//! ```

use serde_json::{Map, Value};

/// A variable a template declares.
#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: String,
    pub description: Option<String>,
    pub default: Option<Value>,
}

/// The variables a template declares in `$vars`, by name.
pub fn variables(template: &Value) -> Result<Vec<Variable>, String> {
    let Some(declared) = template.get("$vars") else {
        return Ok(Vec::new());
    };
    let declared = declared
        .as_object()
        .ok_or("$vars must be an object of variable names")?;
    declared
        .iter()
        .map(|(name, spec)| {
            let spec = spec.as_object().ok_or_else(|| {
                format!(r#"$vars/{name} must be an object such as {{"default": 3}} or {{}}"#)
            })?;
            if let Some(unknown) = spec
                .keys()
                .find(|key| !matches!(key.as_str(), "default" | "description"))
            {
                return Err(format!(
                    "$vars/{name} has unknown key {unknown:?}; use default and description"
                ));
            }
            Ok(Variable {
                name: name.clone(),
                description: spec
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                default: spec.get("default").cloned(),
            })
        })
        .collect()
}

/// The template with every placeholder replaced and `$vars` removed, or
/// every problem found.
pub fn expand(template: &Value, values: &Map<String, Value>) -> Result<Value, Vec<String>> {
    let declared = variables(template).map_err(|problem| vec![problem])?;
    let mut problems = Vec::new();
    let mut scope = values.clone();
    if template.get("$vars").is_some() {
        for name in values.keys() {
            if !declared.iter().any(|variable| variable.name == *name) {
                let known: Vec<&str> = declared.iter().map(|v| v.name.as_str()).collect();
                problems.push(format!(
                    "unknown variable {name:?}; the template declares: {}",
                    known.join(", ")
                ));
            }
        }
        for variable in &declared {
            match (&variable.default, scope.contains_key(&variable.name)) {
                (_, true) => {}
                (Some(default), false) => {
                    scope.insert(variable.name.clone(), default.clone());
                }
                (None, false) => problems.push(format!(
                    "variable {:?} has no value and no default",
                    variable.name
                )),
            }
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let mut body = template.clone();
    if let Some(object) = body.as_object_mut() {
        object.remove("$vars");
    }
    let filled = fill(&body, &scope, "", &mut problems);
    match problems.is_empty() {
        true => Ok(filled),
        false => Err(problems),
    }
}

/// Replaces the placeholders in one string, as `expand` does. Used for
/// output paths.
pub fn expand_text(text: &str, values: &Map<String, Value>) -> Result<String, Vec<String>> {
    let mut problems = Vec::new();
    let filled = fill_text(text, values, "", &mut problems);
    match (filled, problems.is_empty()) {
        (Value::String(text), true) => Ok(text),
        (other, true) => Ok(written(&other).unwrap_or_default()),
        (_, false) => Err(problems),
    }
}

fn fill(node: &Value, scope: &Map<String, Value>, path: &str, problems: &mut Vec<String>) -> Value {
    match node {
        Value::String(text) => fill_text(text, scope, path, problems),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| fill(item, scope, &format!("{path}/{index}"), problems))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let at = format!("{path}/{key}");
                    let key = match fill_text(key, scope, &at, problems) {
                        Value::String(key) => key,
                        other => written(&other).unwrap_or_default(),
                    };
                    (key, fill(value, scope, &at, problems))
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The value at a dotted path such as `item.title` or `rows.0`.
fn lookup<'a>(scope: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    let mut parts = name.split('.');
    let mut value = scope.get(parts.next()?)?;
    for part in parts {
        value = match value {
            Value::Object(fields) => fields.get(part)?,
            Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// How a value reads inside longer text; `None` for lists and objects.
fn written(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        Value::Null => Some(String::new()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn fill_text(
    text: &str,
    scope: &Map<String, Value>,
    path: &str,
    problems: &mut Vec<String>,
) -> Value {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let Some(length) = rest[open..].find("}}") else {
            problems.push(format!("{path}: \"{{{{\" is never closed in {text:?}"));
            break;
        };
        let name = rest[open + 2..open + length].trim();
        let alone = open == 0 && out.is_empty() && open + length + 2 == rest.len();
        match lookup(scope, name) {
            Some(value) if alone => return value.clone(),
            Some(value) => match written(value) {
                Some(words) => {
                    out.push_str(&rest[..open]);
                    out.push_str(&words);
                }
                None => problems.push(format!(
                    "{path}: {name:?} is a list or object and cannot go inside text"
                )),
            },
            None => problems.push(format!("{path}: no value for {name:?}")),
        }
        rest = &rest[open + length + 2..];
    }
    out.push_str(rest);
    Value::String(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn placeholders_keep_their_type_alone_and_become_text_inside_text() {
        let template = json!({
            "$vars": {"title": {}, "hold": {"default": 3}, "who": {"default": {"name": "Ana", "tags": ["a", "b"]}}},
            "duration": "{{hold}}",
            "label": "{{ title }} for {{who.name}} ({{hold}}s, {{who.tags.1}})",
            "{{title}}": ["{{who.tags}}", 7, null]
        });
        assert_eq!(
            expand(&template, &values(json!({"title": "Intro"}))).unwrap(),
            json!({"duration": 3, "label": "Intro for Ana (3s, b)", "Intro": [["a", "b"], 7, null]})
        );
        assert_eq!(
            expand(&template, &values(json!({"title": "x", "hold": 1.5}))).unwrap()["duration"],
            json!(1.5)
        );
    }

    #[test]
    fn every_problem_is_reported() {
        let template = json!({"$vars": {"title": {}, "hold": {"default": 3}}, "a": "{{title}}"});
        let problems = expand(&template, &values(json!({"titel": "x"}))).unwrap_err();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(
            problems[0].contains("unknown variable \"titel\"")
                && problems[0].contains("hold, title")
        );
        assert!(problems[1].contains("\"title\" has no value"));

        let loose = json!({"a": "{{missing}}", "b": ["x {{list}}", "{{open"]});
        let problems = expand(&loose, &values(json!({"list": [1]}))).unwrap_err();
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].starts_with("/a: no value for \"missing\""));
        assert!(problems[1].starts_with("/b/0:"));
        assert!(problems[2].starts_with("/b/1:"));

        assert!(variables(&json!({"$vars": {"a": {"defualt": 1}}})).is_err());
    }

    #[test]
    fn declared_variables_are_listed_and_paths_expand() {
        let template =
            json!({"$vars": {"title": {"description": "Shown first"}, "hold": {"default": 3}}});
        let listed = variables(&template).unwrap();
        assert_eq!(listed[0].default, Some(json!(3)));
        assert_eq!(listed[1].description.as_deref(), Some("Shown first"));
        assert_eq!(
            expand_text(
                "out/{{name}}-{{index}}.json",
                &values(json!({"name": "ana", "index": 2}))
            )
            .unwrap(),
            "out/ana-2.json"
        );
    }
}
