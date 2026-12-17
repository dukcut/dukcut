//! Translate Studio edits against the timeline as it will exist after each
//! operation. The CLI still validates and commits the batch at one revision.
use crate::session::label_placement;
use anyhow::{Context, Result, ensure};
use dukcut_core::{Project, TrackKind, edit, project::Track};
use serde_json::{Value, json};

fn plain(p: &Project, t: &Track) -> bool {
    t.note.is_none()
        && t.language.is_none()
        && t.duck.is_none()
        && t.audio == Default::default()
        && !p.tracks.iter().any(|other| {
            other.duck.as_ref().is_some_and(|d| d.under.contains(&t.id))
                || other
                    .clips
                    .iter()
                    .any(|c| c.matte.as_ref().is_some_and(|m| m.track == t.id))
        })
}
pub fn label_track(id: &str) -> bool {
    id.strip_prefix("label")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
}
pub fn empty(p: &Project) -> Vec<Value> {
    p.tracks
        .iter()
        .filter(|t| t.clips.is_empty() && plain(p, t))
        .map(|t| json!({"op":"remove_track","id":t.id}))
        .collect()
}
pub fn context(p: &Project) -> Value {
    let mut tracks = vec![];
    for t in &p.tracks {
        let mut clips = vec![];
        for c in &t.clips {
            let mut clip = json!({"id":c.id,"start":c.start,"duration":c.duration});
            if let Some(text) = &c.text {
                clip["text"] = json!(text.content);
                clip["position"] = json!(c.position);
            }
            if let Some(id) = &c.composition {
                clip["composition"] = json!(id);
                clip["position"] = json!(c.position);
            }
            clips.push(clip);
        }
        tracks.push(json!({"track":t.id,"kind":t.kind,"clips":clips,"removable":t.clips.is_empty()&&plain(p,t)}));
    }
    json!(tracks)
}
fn push(p: &mut Project, ops: &mut Vec<Value>, op: Value) -> Result<()> {
    edit::apply(p, &serde_json::from_value(op.clone())?).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    ops.push(op);
    Ok(())
}
// One full-frame transparent composition keeps the artwork together on the timeline.
fn illustrate(
    p: &mut Project,
    ops: &mut Vec<Value>,
    op: &Value,
    target: Option<[f32; 2]>,
) -> Result<()> {
    let layers = op["layers"].as_array().context("Missing drawing layers")?;
    ensure!(
        (1..=32).contains(&layers.len()),
        "Expected 1–32 drawing layers"
    );
    let start = op["start"].as_f64().context("Missing drawing start")?;
    let duration = op["duration"]
        .as_f64()
        .context("Missing drawing duration")?;
    let h = op["height"].as_f64().context("Missing drawing height")?;
    ensure!(
        start >= 0. && duration > 0. && h > 0. && h <= 1.,
        "Invalid drawing dimensions or timing"
    );
    let w = h * f64::from(p.output.height) / f64::from(p.output.width);
    let (position, _) = label_placement(&op["position"], target)?;
    let id = (1..)
        .map(|i| format!("drawing{i}"))
        .find(|id| {
            !p.compositions.contains_key(id)
                && !p
                    .tracks
                    .iter()
                    .chain(p.compositions.values().flat_map(|c| &c.tracks))
                    .any(|t| t.id.starts_with(id))
        })
        .unwrap();
    push(p, ops, json!({"op":"add_composition","id":id}))?;
    for (i, layer) in layers.iter().enumerate() {
        let path = layer["path"].as_str().context("Missing drawing path")?;
        let color = layer["color"].as_str().context("Missing drawing color")?;
        ensure!(
            path.trim_start().starts_with(['M', 'm'])
                && path.len() <= 8192
                && color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid drawing path or color"
        );
        let track = format!("{id}_part{i}");
        push(
            p,
            ops,
            json!({"op":"add_track","composition":id,"id":track,"kind":"video"}),
        )?;
        let mut clip = json!({"start":0,"duration":duration,"shape":{"kind":"path","view":[0,0,100,100],"size":[w,h],"path":path,"color":color}});
        if let Some(rotation) = layer.get("rotation") {
            clip["rotation"] = rotation.clone();
        }
        push(p, ops, json!({"op":"add_clip","track":track,"clip":clip}))?;
    }
    let track = if let Some(t) = p.tracks.last().filter(|t| {
        t.kind == TrackKind::Video
            && plain(p, t)
            && t.id.starts_with("drawing")
            && t.clips
                .iter()
                .all(|c| c.start >= start + duration || c.start + c.duration <= start)
    }) {
        t.id.clone()
    } else {
        push(p, ops, json!({"op":"add_track","kind":"video","id":id}))?;
        id.clone()
    };
    push(
        p,
        ops,
        json!({"op":"add_clip","track":track,"clip":{"composition":id,"start":start,"duration":duration,"position":position}}),
    )
}

fn matching(p: &Project, name: &str, start: f64, end: f64) -> Vec<String> {
    p.tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| {
            c.start < end
                && c.start + c.duration > start
                && c.text
                    .as_ref()
                    .is_some_and(|t| t.content.trim().to_lowercase() == name)
        })
        .map(|c| c.id.clone())
        .collect()
}
#[cfg(any(test, feature = "review-smoke"))]
pub fn plan(encoded: &str, target: Option<[f32; 2]>, p: Project) -> Result<String> {
    Ok(checked_plan(encoded, target, p)?.0)
}
pub fn checked_plan(
    encoded: &str,
    target: Option<[f32; 2]>,
    mut p: Project,
) -> Result<(String, Option<String>)> {
    let mut spans = Vec::new();
    let mut ops = vec![];
    let mut removed = vec![];
    let mut clean = false;
    let mut vacated = vec![];
    for mut op in serde_json::from_str::<Vec<Value>>(encoded)? {
        match op["op"].as_str() {
            Some("illustrate") => {
                illustrate(&mut p, &mut ops, &op, target)?;
                continue;
            }
            Some("clean_tracks") => {
                clean = true;
                continue;
            }
            Some("remove_track") => {
                let id = op["id"].as_str().context("Missing track id")?;
                ensure!(
                    empty(&p).iter().any(|o| o["id"] == id),
                    "Only empty, unreferenced tracks can be removed"
                );
                op = json!({"op":"remove_track","id":id});
            }
            Some("remove_text") => {
                let [start, end]: [f64; 2] = serde_json::from_value(op["range"].clone())?;
                ensure!(start >= 0. && end > start, "Invalid removal range");
                let names: Vec<String> = serde_json::from_value(op["texts"].clone())?;
                ensure!(!names.is_empty(), "Specify the text to remove");
                spans.push((start, end));
                for name in names {
                    let name = name.trim().to_lowercase();
                    ensure!(!name.is_empty(), "Empty title");
                    let ids = matching(&p, &name, start, end);
                    ensure!(!ids.is_empty(), "No matching title in range: {name}");
                    for clip in ids {
                        let t = p
                            .tracks
                            .iter()
                            .find(|t| t.clips.iter().any(|c| c.id == clip))
                            .unwrap();
                        let c = t.clips.iter().find(|c| c.id == clip).unwrap();
                        ensure!(
                            c.start >= start - 1e-6 && c.start + c.duration <= end + 1e-6,
                            "Range would remove part of a longer title: {name}"
                        );
                        vacated.push(t.id.clone());
                        push(
                            &mut p,
                            &mut ops,
                            json!({"op":"remove_clip","clip":clip,"ripple":false}),
                        )?;
                    }
                    removed.push((name, start, end));
                }
                continue;
            }
            Some("remove_clip") => {
                if let Some(t) = p.tracks.iter().find(|t| {
                    t.clips
                        .iter()
                        .any(|c| c.id == op["clip"] && c.text.is_some())
                }) {
                    if let Some(c) = t.clips.iter().find(|c| c.id == op["clip"]) {
                        spans.push((c.start, c.start + c.duration));
                    }
                    vacated.push(t.id.clone());
                }
            }
            Some("move_label") => {
                ensure!(
                    p.tracks
                        .iter()
                        .flat_map(|t| &t.clips)
                        .any(|c| c.id == op["clip"] && c.text.is_some()),
                    "Select a title clip"
                );
                ensure!(
                    !op["position"].is_null() || target.is_some(),
                    "Missing title position"
                );
                let (position, _) = label_placement(&op["position"], target)?;
                op = json!({"op":"set","clip":op["clip"],"fields":{"position":position}});
            }
            Some("punch_in") if op["to"].is_null() && target.is_some() => op["to"] = json!(target),
            Some("label") => {
                let start = op["start"].as_f64().context("Missing start")?;
                let end = start + op["duration"].as_f64().context("Missing duration")?;
                let (position, align) = label_placement(&op["position"], target)?;
                let mut text = json!({"content":op["content"]});
                if let Some(align) = align {
                    text["align"] = json!(align);
                    text["max_width"] = json!(0.36);
                }
                let free = p.tracks.iter().rev().find(|t| {
                    t.kind == TrackKind::Video
                        && label_track(&t.id)
                        && plain(&p, t)
                        && t.clips.iter().all(|c| {
                            c.text.is_some() && (c.start >= end || c.start + c.duration <= start)
                        })
                });
                let id = if let Some(t) = free {
                    t.id.clone()
                } else {
                    let id = (1..)
                        .map(|n| format!("label{n}"))
                        .find(|id| !p.tracks.iter().any(|t| t.id == *id))
                        .unwrap();
                    push(
                        &mut p,
                        &mut ops,
                        json!({"op":"add_track","id":id,"kind":"video"}),
                    )?;
                    id
                };
                op = json!({"op":"add_clip","track":id,"clip":{"start":op["start"],"duration":op["duration"],"position":position,"text":text}});
            }
            _ => {}
        }
        push(&mut p, &mut ops, op)?;
    }
    for (name, start, end) in removed {
        ensure!(
            matching(&p, &name, start, end).is_empty(),
            "Title still present: {name}"
        );
    }
    for op in empty(&p) {
        let id = op["id"].as_str().unwrap();
        if clean || (label_track(id) && vacated.iter().any(|s| s == id)) {
            push(&mut p, &mut ops, op)?;
        }
    }
    ensure!(!ops.is_empty(), "No eligible empty tracks");
    // A track can disappear while another layer (even the initial placeholder)
    // still contributes a title. Report the simulated result independently of the agent.
    let result = if spans.is_empty() {
        None
    } else {
        let remaining = p
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| {
                spans
                    .iter()
                    .any(|&(a, b)| c.start < b && c.start + c.duration > a)
            })
            .filter_map(|c| {
                c.text
                    .as_ref()
                    .map(|text| format!("“{}” ({})", text.content, c.id))
            })
            .collect::<Vec<_>>();
        Some(if remaining.is_empty() {
            "No text clips left in the edited ranges".to_owned()
        } else {
            format!("Text remaining in edited ranges · {}", remaining.join(", "))
        })
    };
    Ok((serde_json::to_string(&ops)?, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review;
    use std::fs;
    const INTRO: &str = r#"{"version":1,"output":{"width":640,"height":360,"fps":30},"tracks":[
        {"id":"v1","kind":"video","clips":[{"id":"placeholder","text":{"content":"main"},"start":0,"duration":3}]},
        {"id":"label1","kind":"video","clips":[{"id":"c2","text":{"content":"adios"},"start":1,"duration":2}]},
        {"id":"label2","kind":"video","clips":[{"id":"c3","text":{"content":"Capítulo"},"start":15,"duration":4}]},
        {"id":"label3","kind":"video","clips":[]}
    ]}"#;
    fn intro() -> Project {
        Project::parse(INTRO).unwrap()
    }
    const ART: &str = r##"{"summary":"Saludo","ops":[{"op":"illustrate","start":4,"duration":2,"height":0.5,"layers":[{"color":"#ff8800","path":"M10 10H90V90H10Z"},{"color":"#00ffff","path":"M60 40H80V60H60Z","rotation":[{"t":0,"v":0},{"t":1,"v":180}]}]}]}"##;
    #[test]
    fn drawing_layers() -> Result<()> {
        let (_, ops) = review::parse(ART)?.unwrap();
        let encoded = plan(&ops, Some([0.5, -0.5]), intro())?;
        let p = simulate(&encoded)?;
        assert_eq!(p.tracks.len(), intro().tracks.len() + 1);
        assert_eq!(p.compositions["drawing1"].tracks.len(), 2);
        assert!(plan(&ops.replace("#ff8800", "bad"), None, intro()).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "Requires the DukCut CLI"]
    fn drawing_pixels() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("project.json");
        fs::write(&path, INTRO)?;
        let (_, ops) = review::parse(ART)?.unwrap();
        let proposal = review::validate(
            &path,
            dukcut_core::sha256::hex(INTRO.as_bytes()),
            plan(&ops, Some([0.5, -0.5]), intro())?,
            dir.path().join("preview.png"),
        )?;
        assert_eq!(fs::read_to_string(&path)?, INTRO);
        review::apply(&path, &proposal)?;
        for (t, x) in [("4", 516), ("5", 444)] {
            let out = dir.path().join(format!("{t}.png"));
            review::run(
                review::cli()
                    .arg("frame")
                    .arg(&path)
                    .arg("--at")
                    .arg(t)
                    .arg("-o")
                    .arg(&out),
            )?;
            let img = image::open(out)?.into_rgb8();
            assert!(img.get_pixel(x, 90)[2] > 200);
            assert!(img.get_pixel(480, 90)[0] > 200);
            assert!(img.get_pixel(320, 180)[0] < 20);
        }
        Ok(())
    }
    #[test]
    #[ignore = "Sends only a synthetic illustration request to the signed-in Codex CLI"]
    fn live_drawing() -> Result<()> {
        let (tx, _rx) = std::sync::mpsc::channel();
        let data = json!({"output":[640,360,30],"timeline":context(&intro()),"playhead":4,"active_mark":null,"history":["You   Pon un monito saludando aquí. Cited region: {\"seconds\":4,\"rect\":[0.6,0.1,0.9,0.4],\"to\":[0.5,-0.5]}","Importa una imagen del monito con + Import."]});
        let prompt = format!("{}\n{data}\nRequest: Ilústralo tú", review::INSTRUCTIONS);
        let answer = crate::jobs::agent(false, prompt, &tx)?;
        let (summary, ops) = review::parse(&answer)?.context("Expected illustration")?;
        eprintln!("{summary}");
        let encoded = plan(&ops, None, intro())?;
        let p = simulate(&encoded)?;
        let art = &p.compositions["drawing1"];
        assert!(art.tracks.len() > 1);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("project.json");
        fs::write(&path, INTRO)?;
        let proposal = review::validate(
            &path,
            dukcut_core::sha256::hex(INTRO.as_bytes()),
            encoded,
            dir.path().join("preview.png"),
        )?;
        review::apply(&path, &proposal)?;
        let out = dir.path().join("frame.png");
        review::run(
            review::cli()
                .arg("frame")
                .arg(&path)
                .arg("--at")
                .arg("4.5")
                .arg("-o")
                .arg(&out),
        )?;
        let img = image::open(&out)?.into_rgb8();
        assert!(
            image::imageops::crop_imm(&img, 384, 36, 192, 108)
                .to_image()
                .pixels()
                .any(|p| p[0] > 80)
        );
        if let Some(dest) = std::env::var_os("DUKCUT_DRAWING_SAMPLE") {
            fs::copy(out, dest)?;
        }
        Ok(())
    }
    fn simulate(encoded: &str) -> Result<Project> {
        let mut p = intro();
        for op in serde_json::from_str::<Vec<edit::Op>>(encoded)? {
            edit::apply(&mut p, &op).map_err(|e| anyhow::anyhow!("{e:?}"))?;
        }
        Ok(p)
    }
    const REMOVE: &str = r#"[{"op":"remove_text","texts":["main","adios"],"range":[0,3]}]"#;
    #[test]
    fn clean_and_move_in_place() -> Result<()> {
        let ops = plan(
            r#"[{"op":"move_label","clip":"c3","position":"top_left"},{"op":"clean_tracks"}]"#,
            None,
            intro(),
        )?;
        let p = simulate(&ops)?;
        assert_eq!(p.tracks.len(), 3);
        let c = &p.tracks[2].clips[0];
        assert_eq!(c.id, "c3");
        assert_eq!(json!(c.position), json!([-0.6, -0.75]));
        assert!(plan(r#"[{"op":"remove_track","id":"v1"}]"#, None, intro()).is_err());
        assert!(
            plan(
                r#"[{"op":"move_label","clip":"bad","position":"left"}]"#,
                None,
                intro()
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn reuse_only_when_free() -> Result<()> {
        let ops = plan(
            r#"[{"op":"label","content":"A","start":1,"duration":1},{"op":"label","content":"B","start":2,"duration":2},{"op":"label","content":"C","start":3,"duration":1}]"#,
            None,
            intro(),
        )?;
        let p = simulate(&ops)?;
        assert_eq!(p.tracks.len(), 4);
        assert_eq!(p.tracks[3].clips.len(), 2);
        assert!(
            p.tracks[2]
                .clips
                .iter()
                .any(|c| c.text.as_ref().unwrap().content == "C")
        );
        Ok(())
    }
    #[test]
    fn validates_final_text_layers() -> Result<()> {
        let (_, report) = checked_plan(r#"[{"op":"remove_clip","clip":"c2"}]"#, None, intro())?;
        assert!(report.unwrap().contains("“main” (placeholder)"));
        let p = simulate(&plan(REMOVE, None, intro())?)?;
        assert!(p.tracks.iter().flat_map(|t| &t.clips).all(|c| c.id == "c3"));
        assert_eq!(crate::duration_of(&p)?, 19.);
        assert!(plan(r#"[{"op":"remove_text","texts":["main"],"range":[0,3]},{"op":"label","content":"main","start":1,"duration":1}]"#,None,intro()).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "Uses local DukCut CLI"]
    fn intro_pixels() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("project.json");
        fs::write(&path, INTRO)?;
        let frame = |t: &str, name: &str| -> Result<image::GrayImage> {
            let out = dir.path().join(format!("{name}-{t}.png"));
            review::run(
                review::cli()
                    .arg("frame")
                    .arg(&path)
                    .arg("--at")
                    .arg(t)
                    .arg("-o")
                    .arg(&out),
            )?;
            Ok(image::open(out)?.into_luma8())
        };
        let later = frame("16.7", "before")?;
        assert!(frame("0.5", "before")?.pixels().any(|p| p[0] > 128));
        let proposal = review::validate(
            &path,
            dukcut_core::sha256::hex(INTRO.as_bytes()),
            plan(REMOVE, None, intro())?,
            dir.path().join("compare.png"),
        )?;
        assert_eq!(fs::read_to_string(&path)?, INTRO);
        review::apply(&path, &proposal)?;
        for at in ["0.5", "2.5"] {
            assert!(frame(at, "after")?.pixels().all(|p| p[0] < 20));
        }
        assert_eq!(later, frame("16.7", "after")?);
        Ok(())
    }
    #[test]
    #[ignore = "Synthetic timeline sent to both signed-in agents"]
    fn live_intro_cleanup() -> Result<()> {
        let (tx, _rx) = std::sync::mpsc::channel();
        let prompt = format!(
            "{}\\n{}\\nRequest: Quita «main» y «adios» del inicio. Mueve «Capítulo» a la esquina superior izquierda y limpia las pistas vacías.",
            review::INSTRUCTIONS,
            context(&intro())
        );
        for claude in [false, true] {
            let answer = crate::jobs::agent(claude, prompt.clone(), &tx)?;
            let (_, ops) = review::parse(&answer)?.context("Expected edits")?;
            eprintln!("{}: {ops}", crate::models::AGENTS[claude as usize]);
            let p = simulate(&plan(&ops, None, intro())?)?;
            assert_eq!(p.tracks.len(), 1);
            assert_eq!(p.tracks[0].clips[0].id, "c3");
            assert_eq!(json!(p.tracks[0].clips[0].position), json!([-0.6, -0.75]));
        }
        Ok(())
    }
}
