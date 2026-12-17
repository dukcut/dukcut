//! Conservative eligibility for direct AVFoundation playback. Unknown visual or
//! audio fields use the compositor, even if they might be no-ops.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
#[derive(Debug, Clone)]
pub struct Cut {
    pub file: PathBuf,
    pub source: f64,
    pub start: f64,
    pub duration: f64,
    pub audio: bool,
}
fn fields(v: &Value, allowed: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|m| m.keys().all(|k| allowed.contains(&k.as_str())))
}
pub fn plan(path: &Path) -> Result<Vec<Cut>> {
    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let out = &v["output"];
    ensure!(
        fields(
            out,
            &["width", "height", "fps", "background", "sample_rate"]
        ),
        "Output processing"
    );
    let mut clips = None;
    for t in v["tracks"].as_array().context("Missing tracks")? {
        let list = t["clips"].as_array().context("Missing clips")?;
        if list.is_empty() {
            continue;
        }
        ensure!(
            clips.is_none() && t["kind"] == "video" && fields(t, &["kind", "id", "clips"]),
            "Mixed tracks"
        );
        clips = Some(list);
    }
    let mut cuts = Vec::new();
    let mut sources = HashMap::new();
    for c in clips.context("No footage")? {
        ensure!(
            fields(c, &["id", "asset", "start", "duration", "in", "markers"]),
            "Clip effects"
        );
        let asset = &v["assets"][c["asset"].as_str().context("Generated clip")?];
        ensure!(
            fields(asset, &["path", "fingerprint", "transcript"]),
            "Special source"
        );
        let file = path
            .parent()
            .unwrap()
            .join(asset["path"].as_str().context("Missing file")?);
        let start = c["start"].as_f64().unwrap_or_default();
        let source = c["in"].as_f64().unwrap_or_default();
        let duration = c["duration"].as_f64().context("Missing duration")?;
        ensure!(
            file.is_file() && source >= 0. && duration > 0.,
            "Invalid source"
        );
        if !sources.contains_key(&file) {
            let info = crate::review::run(crate::review::cli().arg("probe").arg(&file))?;
            let video = &info["video"];
            ensure!(
                info["still"] == false
                    && video["width"] == out["width"]
                    && video["height"] == out["height"]
                    && video["rotation"] == 0
                    && video["mirrored"] == false
                    && video["color"]["hdr"].is_null()
                    && matches!(video["codec"].as_str(), Some("h264" | "hevc" | "prores")),
                "Needs composition"
            );
            sources.insert(file.clone(), info);
        }
        let info = &sources[&file];
        ensure!(
            source + duration <= info["duration"].as_f64().unwrap_or_default() + 0.00001,
            "Beyond source"
        );
        cuts.push(Cut {
            file,
            source,
            start,
            duration,
            audio: !info["audio"].is_null(),
        });
    }
    cuts.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut end = 0.;
    for cut in &cuts {
        ensure!((cut.start - end).abs() < 0.000001, "Gap or overlap");
        end = cut.start + cut.duration;
    }
    Ok(cuts)
}

#[cfg(test)]
mod tests {
    use super::plan;
    use serde_json::json;
    use std::fs;

    #[test]
    fn mixed_tracks_and_effects_require_composition() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.json");
        let clip = json!({"asset":"a","start":0,"duration":2});
        let track = json!({"id":"V1","kind":"video","clips":[clip]});
        let mut project = json!({"output":{"width":320,"height":180,"fps":30},"tracks":[track,{"id":"A1","kind":"audio","clips":[clip]}]});
        fs::write(&path, project.to_string()).unwrap();
        assert!(
            plan(&path)
                .unwrap_err()
                .to_string()
                .contains("Mixed tracks")
        );
        project["tracks"][1]["clips"] = json!([]);
        project["tracks"][0]["clips"][0]["opacity"] = json!(0.5);
        fs::write(&path, project.to_string()).unwrap();
        assert!(
            plan(&path)
                .unwrap_err()
                .to_string()
                .contains("Clip effects")
        );
    }
    #[test]
    #[ignore = "requires FFmpeg and DukCut"]
    fn trimmed_sources_are_ordered_and_gaps_fall_back() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cut.json");
        assert!(
            crate::review::tool("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x180:rate=30",
                    "-t",
                    "3",
                    "-c:v",
                    "libx264"
                ])
                .arg(dir.path().join("clip.mp4"))
                .status()?
                .success()
        );
        let mut project = json!({"output":{"width":320,"height":180,"fps":30},"assets":{"a":{"path":"clip.mp4"}},"tracks":[{"id":"v","kind":"video","clips":[{"asset":"a","start":1,"duration":1},{"asset":"a","start":0,"in":2,"duration":1}]}]});
        fs::write(&path, project.to_string())?;
        let cuts = plan(&path)?;
        assert_eq!((cuts[0].source, cuts[1].source), (2., 0.));
        project["tracks"][0]["clips"][0]["start"] = json!(1.5);
        fs::write(&path, project.to_string())?;
        assert!(plan(&path).is_err());
        Ok(())
    }
}
