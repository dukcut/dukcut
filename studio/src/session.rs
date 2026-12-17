use crate::review::{self, Proposal};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const WELCOME: &str = r#"{"question":"¿Cómo quieres configurar tu proyecto? También puedes contarme tu idea directamente.","options":["Rápida · plataforma, formato y entrega","Guiada · también ritmo, texto, color y sonido","A fondo · referencias y decisiones visuales"]}"#;
const PENDING: &str = "Status: not set up";
pub(crate) const GUIDE: &str = r#"This is the first DukCut session. Continue the setup dialogue in the user's language, group related decisions in one interactive JSON questions array with visual examples. Quick: audience, platform, dimensions, fps, render destination (per video out/ or shared renders/) and review checkpoints. State defaults. Guided: also cover Style headings. In depth: discuss references and alternatives, never pretend to have viewed media or run tools. Skip answered questions. When agreed return ONLY {"summary":"describe choices","setup":{"width":1920,"height":1080,"fps":30,"destination":"out","style":"shared decisions in English","brief":"video-specific brief in English"}}. Destination is out or renders. Ordinary editing requests can still use ops."#;

pub fn init(dir: &Path) -> Result<PathBuf> {
    ensure!(!dir.try_exists()?, "Choose a new project folder");
    review::run(review::cli().arg("init").arg(dir))?;
    Ok(dir.join("videos/main/project.json"))
}
pub fn root(path: &Path) -> Option<&Path> {
    let videos = path.parent()?.parent()?;
    (videos.file_name()? == "videos")
        .then(|| videos.parent())
        .flatten()
}
pub fn start(path: &Path) -> (String, Vec<String>) {
    let session = Session::read(path);
    let name = session
        .as_ref()
        .and_then(|_| root(path))
        .unwrap_or(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let greeting = if session.is_some_and(|s| s.pending()) {
        vec![WELCOME.to_owned()]
    } else {
        vec![]
    };
    (name, greeting)
}
pub fn export_dir(path: &Path) -> Option<PathBuf> {
    let session = Session::read(path)?;
    if session
        .style
        .lines()
        .any(|s| s.ends_with(" fps · renders/"))
    {
        Some(root(path)?.join("renders"))
    } else if session.style.lines().any(|s| s.ends_with(" fps · out/")) {
        Some(path.parent()?.join("out"))
    } else {
        None
    }
}
#[derive(Debug)]
pub struct Session {
    brief: String,
    style: String,
    notes: String,
}
impl Session {
    pub fn read(path: &Path) -> Option<Self> {
        let root = root(path)?;
        Some(Self {
            brief: fs::read_to_string(root.join(crate::workspace::BRIEF)).unwrap_or_default(),
            style: fs::read_to_string(root.join("STYLE.md")).ok()?,
            notes: fs::read_to_string(path.with_file_name("NOTES.md")).ok()?,
        })
    }
    pub fn pending(&self) -> bool {
        self.style.lines().any(|l| l == PENDING)
    }
    pub fn prompt(&self) -> String {
        format!(
            "{}\nProject data: {}",
            if self.pending() { GUIDE } else { "" },
            json!({"shared_project_brief":self.brief,"style":self.style,"video":self.notes})
        )
    }
    pub fn propose(
        self,
        path: &Path,
        revision: String,
        answer: &Value,
        image: PathBuf,
    ) -> Result<Proposal> {
        ensure!(self.pending(), "Project already configured");
        let v = &answer["setup"];
        let destination = match v["destination"].as_str() {
            Some("renders") => "renders",
            Some("out") => "out",
            _ => anyhow::bail!("Choose out or renders"),
        };
        let field = |k: &str| {
            v[k].as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() < 8000)
                .context("Missing setup details")
        };
        let style = field("style")?;
        let brief = field("brief")?;
        let fields = json!({"width":v["width"],"height":v["height"],"fps":v["fps"]});
        for k in ["width", "height"] {
            ensure!(
                fields[k].as_u64().is_some_and(|n| (16..=8192).contains(&n)),
                "Invalid size"
            );
        }
        ensure!(
            fields["fps"]
                .as_f64()
                .is_some_and(|n| (1.0..=240.).contains(&n)),
            "Invalid fps"
        );
        let project: Value = serde_json::from_slice(&fs::read(path)?)?;
        let mut proposal = if ["width", "height", "fps"]
            .iter()
            .all(|k| project["output"][k].as_f64() == fields[k].as_f64())
        {
            Proposal {
                revision,
                ops: "[]".into(),
                diff: String::new(),
                preview: Default::default(),
                movie: None,
                summary: None,
                setup: None,
            }
        } else {
            review::validate(
                path,
                revision,
                json!([{"op":"set_output","fields":fields}]).to_string(),
                image,
            )?
        };
        let format = format!(
            "{} × {} · {} fps · {destination}/",
            v["width"], v["height"], v["fps"]
        );
        proposal.summary = Some(format!("{format}\n{style}\n{brief}"));
        proposal.diff.push_str("\nSTYLE.md · NOTES.md");
        proposal.setup = Some(Box::new(Setup {
            before: self,
            details: format!("## Studio\n\n{format}\n\n{style}"),
            brief: brief.into(),
            shared: destination == "renders",
        }));
        Ok(proposal)
    }
}
#[derive(Debug)]
pub struct Setup {
    before: Session,
    details: String,
    brief: String,
    shared: bool,
}
impl Setup {
    pub fn prepare(&self, path: &Path) -> Result<impl FnOnce() -> Result<()> + use<>> {
        let root = root(path).context("Missing project folder")?;
        let video = path.parent().unwrap();
        let style = root.join("STYLE.md");
        let notes = video.join("NOTES.md");
        let stage = |file: &Path, old: &str, new: String| -> Result<tempfile::NamedTempFile> {
            ensure!(
                fs::read_to_string(file)? == old,
                "Setup files changed. Reopen project."
            );
            let tmp = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
            fs::write(tmp.path(), new)?;
            Ok(tmp)
        };
        let a = stage(
            &style,
            &self.before.style,
            self.before.style.replacen(PENDING, &self.details, 1),
        )?;
        let b = stage(
            &notes,
            &self.before.notes,
            self.before
                .notes
                .replacen("## Brief", &format!("## Brief\n\n{}", self.brief), 1)
                .replace("- Not written yet.", ""),
        )?;
        let dest = if self.shared {
            root.join("renders")
        } else {
            video.join("out")
        };
        Ok(move || {
            fs::create_dir_all(dest)?;
            b.persist(notes)?;
            a.persist(style)?;
            Ok(())
        })
    }
}

// Canvas coordinates refer to the center of the text, not its first glyph.
// Keep corner titles inset and leave room for wrapping on either side.
pub(super) fn label_placement(
    position: &Value,
    target: Option<[f32; 2]>,
) -> Result<([f64; 2], Option<&str>)> {
    let Some(name) = position.as_str() else {
        if position.is_null() {
            return Ok((target.unwrap_or_default().map(f64::from), None));
        }
        let xy: [f64; 2] =
            serde_json::from_value(position.clone()).context("Invalid label position")?;
        ensure!(xy.iter().all(|v| v.abs() <= 1.), "Invalid label position");
        return Ok((xy, None));
    };
    let xy = match name {
        "top_left" => [-0.6, -0.75],
        "top" => [0., -0.75],
        "top_right" => [0.6, -0.75],
        "left" => [-0.6, 0.],
        "center" => [0., 0.],
        "right" => [0.6, 0.],
        "bottom_left" => [-0.6, 0.75],
        "bottom" => [0., 0.75],
        "bottom_right" => [0.6, 0.75],
        _ => anyhow::bail!("Unknown label position: {name}"),
    };
    let align = if xy[0] < 0. {
        Some("left")
    } else if xy[0] > 0. {
        Some("right")
    } else {
        None
    };
    Ok((xy, align))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn blank() -> dukcut_core::Project {
        dukcut_core::Project::parse(
            r#"{"version":1,"output":{"width":1920,"height":1080,"fps":30},"tracks":[]}"#,
        )
        .unwrap()
    }
    #[test]
    fn title_positions_follow_screen_axes() -> Result<()> {
        for (name, xy) in [
            ("top_left", [-0.6, -0.75]),
            ("top_right", [0.6, -0.75]),
            ("bottom_left", [-0.6, 0.75]),
            ("bottom_right", [0.6, 0.75]),
            ("center", [0., 0.]),
        ] {
            assert_eq!(label_placement(&json!(name), None)?.0, xy);
        }
        assert_eq!(
            label_placement(&Value::Null, Some([-0.5, -0.25]))?.0,
            [-0.5, -0.25]
        );
        assert_eq!(label_placement(&json!([-0.6, 0.75]), None)?.0, [-0.6, 0.75]);
        assert!(label_placement(&json!("unknown"), None).is_err());
        assert!(label_placement(&json!([0, 1.1]), None).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "Uses DukCut CLI to verify rendered pixels"]
    fn title_pixels() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("timeline.json");
        fs::write(
            &path,
            r#"{"version":1,"output":{"width":1920,"height":1080,"fps":30},"tracks":[{"kind":"video","id":"v1","clips":[]}]}"#,
        )?;
        let corners = ["top_left", "top_right", "bottom_left", "bottom_right"];
        let labels:Vec<_>=corners.iter().enumerate().map(|(i,name)|json!({"op":"label","content":"01 · Boceto inicial","start":15+i*5,"duration":4,"position":name})).collect();
        let ops = crate::titles::plan(&serde_json::to_string(&labels)?, None, blank())?;
        let mut p = review::validate(
            &path,
            dukcut_core::sha256::hex(&fs::read(&path)?),
            ops,
            tmp.path().join("preview.png"),
        )?;
        p.summary = Some("Titles".into());
        assert!(review::description(&p).contains("Top left (-0.60, -0.75)"));
        review::apply(&path, &p)?;
        for (i, name) in corners.iter().enumerate() {
            let out = tmp.path().join(format!("{name}.png"));
            review::run(
                review::cli()
                    .arg("frame")
                    .arg(&path)
                    .arg("--at")
                    .arg(format!("{}.7", 16 + 5 * i))
                    .arg("-o")
                    .arg(&out),
            )?;
            let frame = image::open(out)?.into_luma8();
            let mut bounds = [1920, 1080, 0, 0];
            for (x, y, _) in frame.enumerate_pixels().filter(|(_, _, p)| p[0] > 128) {
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
            }
            eprintln!("{name}: {bounds:?}");
            let [x, y, r, b] = bounds;
            assert!(x > 0 && y > 0 && x < r && y < b && r < 1919 && b < 1079);
            assert!(if i % 2 == 0 { r < 960 } else { x > 960 });
            assert!(if i < 2 { b < 540 } else { y > 540 });
        }
        Ok(())
    }

    #[test]
    #[ignore = "Uses signed-in providers with a synthetic title request"]
    fn live_title_placement() -> Result<()> {
        let (tx, _) = std::sync::mpsc::channel();
        for claude in [false, true] {
            let prompt = format!(
                "{}\nClips: V1, c1 0-300. Request: Añade el título «Ejemplo» en la esquina superior izquierda del segundo 15 al 19.",
                review::INSTRUCTIONS
            );
            let answer = crate::jobs::agent(claude, prompt, &tx)?;
            let (_, ops) = review::parse(&answer)?.context("Expected a proposal")?;
            let ops = crate::titles::plan(&ops, None, blank())?;
            let parsed: Value = serde_json::from_str(&ops)?;
            let xy = &parsed[1]["clip"]["position"];
            eprintln!("{} {xy}", crate::models::AGENTS[claude as usize]);
            assert_eq!(*xy, json!([-0.6, -0.75]));
        }
        Ok(())
    }
    #[test]
    fn laser_target_and_legacy_notes() -> Result<()> {
        let mut n: review::Note = serde_json::from_str(
            r#"{"time":2,"rect":[0.6,0.1,0.6,0.1],"text":"","resolved":false}"#,
        )?;
        n.trace([0.6, 0.1]);
        n.trace([0.9, 0.4]);
        n.trace([0.7, 0.2]);
        assert_eq!(n.target(), [0.5, -0.5]);
        assert_eq!(
            label_placement(&Value::Null, Some(n.target()))?.0,
            [0.5, -0.5]
        );
        Ok(())
    }
    #[test]
    #[ignore = "Requires DukCut CLI"]
    fn init_setup_and_label() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("My video");
        let path = init(&dir)?;
        assert!(init(&dir).is_err());
        let rev = || dukcut_core::sha256::hex(&fs::read(&path).unwrap());
        let data = json!({"setup":{"width":360,"height":640,"fps":25,"style":"Shorts","brief":"Opening","destination":"renders"}});
        let proposal =
            Session::read(&path)
                .unwrap()
                .propose(&path, rev(), &data, dir.join("setup.png"))?;
        assert!(Session::read(&path).unwrap().pending());
        review::apply(&path, &proposal)?;
        let state = Session::read(&path).unwrap();
        assert!(
            !state.pending() && state.notes.contains("Opening") && dir.join("renders").is_dir()
        );
        assert_eq!(export_dir(&path), Some(dir.join("renders")));
        let ops = crate::titles::plan(
            r#"[{"op":"label","content":"Aquí","start":0,"duration":1}]"#,
            Some([0.5, -0.5]),
            dukcut_core::Project::parse(&fs::read_to_string(&path)?)?,
        )?;
        review::validate(&path, rev(), ops, dir.join("label.png"))?;
        Ok(())
    }
}
