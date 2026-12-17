use anyhow::{Result, ensure};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
};
pub enum Event {
    ProjectBrief(String),
    AgentProgress(&'static str),
    Exported(PathBuf),
    Direct(Vec<crate::live::Cut>),
    Poster(PathBuf, f64),
    First(PathBuf, f64, f64),
    Ready(PathBuf),
    Review(crate::review::Proposal),
    Notice(crate::Notice),
    Reload,

    Strip(Vec<PathBuf>, Vec<f32>),
    Log(String),
    Done,
    Delta(String),
    PreviewError(String),
    Stats(String),
}
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let out = cmd
        .output()
        .map_err(|e| anyhow::anyhow!("{:?}: {e}", cmd.get_program()))?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}
pub fn preview(
    project: &Path,
    dir: &Path,
    duration: f64,
    tx: &Sender<Event>,
    scale: f64,
    active: std::sync::Weak<()>,
) -> Result<()> {
    let movie = dir.join("preview.mp4");
    // Avoid a stale, minutes-long render competing with the next edit or project.
    let log = dir.join("preview.log");
    let file = std::fs::File::create(&log)?;
    let mut child = crate::review::cli()
        .arg("render")
        .arg(project)
        .args([
            "--codec",
            "h264",
            "--scale",
            &scale.to_string(),
            "--preset",
            "ultrafast",
            "--keyint",
            "15",
            "--json",
            "-o",
        ])
        .arg(&movie)
        .stdout(file.try_clone()?)
        .stderr(file)
        .spawn()?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if active.strong_count() == 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    };
    ensure!(status.success(), "{}", std::fs::read_to_string(&log)?);
    if std::env::var_os("DUKCUT_SMOKE").is_some() {
        eprintln!("{}", std::fs::read_to_string(log)?);
    }
    tx.send(Event::Ready(movie.clone()))?;
    strips(
        &[crate::live::Cut {
            file: movie,
            source: 0.,
            start: 0.,
            duration,
            audio: true,
        }],
        dir,
        duration,
        tx,
    )
}
pub fn strips(
    cuts: &[crate::live::Cut],
    dir: &Path,
    duration: f64,
    tx: &Sender<Event>,
) -> Result<()> {
    let count = (duration * 2.).ceil().clamp(1., 96.) as usize;
    let mut images = Vec::new();
    let mut peaks = vec![0f32; 4096];
    for (i, c) in cuts.iter().enumerate() {
        let n = (((c.start + c.duration) / duration * count as f64).round() as usize)
            .saturating_sub(images.len());
        let input = || {
            let mut cmd = crate::review::tool("ffmpeg");
            cmd.args([
                "-nostdin",
                "-v",
                "error",
                "-ss",
                &c.source.to_string(),
                "-i",
            ])
            .arg(&c.file)
            .args(["-t", &c.duration.to_string()]);
            cmd
        };
        if n > 0 {
            let filter = format!(
                "fps={}:round=up,scale=100:54:force_original_aspect_ratio=decrease,pad=100:54:(ow-iw)/2:(oh-ih)/2",
                n as f64 / c.duration
            );
            run(input()
                .args(["-vf", &filter, "-frames:v", &n.to_string()])
                .arg(dir.join(format!("strip-{i}-%d.jpg"))))?;
            images.extend(
                (1..=n)
                    .map(|j| dir.join(format!("strip-{i}-{j}.jpg")))
                    .take_while(|p| p.exists()),
            );
        }
        if !c.audio {
            continue;
        }
        if cuts.len() == 1
            && run(crate::review::tool("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "a:0",
                    "-show_entries",
                    "stream=index",
                    "-of",
                    "csv=p=0",
                ])
                .arg(&c.file))?
            .is_empty()
        {
            continue;
        }
        let mut child = input()
            .args(["-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
            .stdout(Stdio::piped())
            .spawn()?;
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut sample = [0; 2];
        let mut j = 0usize;
        use std::io::Read;
        while reader.read_exact(&mut sample).is_ok() {
            let index = (((c.start + j as f64 / 8000.) / duration * 4096.) as usize).min(4095);
            peaks[index] =
                peaks[index].max(i16::from_le_bytes(sample).unsigned_abs() as f32 / 32768.);
            j += 1;
        }
        ensure!(child.wait()?.success(), "Could not decode waveform");
    }
    tx.send(Event::Strip(images, peaks))?;
    Ok(())
}
pub fn agent(claude: bool, prompt: String, tx: &Sender<Event>) -> Result<String> {
    with_images(claude, None, None, prompt, tx, &[], false)
}
pub fn with_images(
    claude: bool,
    model: Option<&str>,
    effort: Option<&str>,
    mut prompt: String,
    tx: &Sender<Event>,
    images: &[PathBuf],
    research: bool,
) -> Result<String> {
    let mut answer = String::new();
    let dir = tempfile::tempdir()?;
    let mut command = if claude {
        crate::review::tool("claude")
    } else {
        crate::review::tool("codex")
    };
    if !claude {
        if research {
            command.arg("--search");
        }
        command.arg("exec");
    }
    if let Some(id) = model {
        command.arg("--model").arg(id);
        if let Some(value) = effort {
            if claude {
                command.arg("--effort").arg(value);
            } else {
                command.arg("-c").arg(format!(
                    "model_reasoning_effort={}",
                    serde_json::to_string(value)?
                ));
            }
        }
    }
    if claude {
        if !images.is_empty() {
            command.args(["--input-format", "stream-json"]);
            let pngs = images
                .iter()
                .map(std::fs::read)
                .collect::<std::io::Result<Vec<_>>>()?;
            prompt = claude_message(&prompt, &pngs);
        }
        command.args([
            "-p",
            "--verbose",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--no-session-persistence",
            "--tools",
            if research { "WebSearch" } else { "" },
        ]);
    } else {
        command.args([
            // Studio supplies its own editing context. Skip unrelated user MCP
            // servers and plugins while retaining the signed-in Codex session.
            "--ignore-user-config",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
        ]);
        for file in images {
            command.arg("--image").arg(file);
        }
        command.args(["--json", "-"]);
    }
    if claude && research {
        command.args(["--allowedTools", "WebSearch"]);
    }
    // Keep non-interactive CLI diagnostics out of the editor terminal.
    // A file avoids blocking the child when stderr fills a pipe.
    let diagnostics = dir.path().join("agent.stderr");
    command.stderr(std::fs::File::create(&diagnostics)?);
    let mut streamed = false;
    let mut child = command
        .current_dir(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().unwrap().write_all(prompt.as_bytes());
    for line in BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
    {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
            if claude {
                // Web search may yield multiple intermediate text blocks. Use only the final result.
                if !research
                    && let Some(text) = v.pointer("/event/delta/text").and_then(|v| v.as_str())
                {
                    if !streamed {
                        let _ = tx.send(Event::Log(String::new()));
                    }
                    streamed = true;
                    answer.push_str(text);
                    let _ = tx.send(Event::Delta(text.into()));
                } else if (!streamed || v["is_error"] == true)
                    && let Some(text) = v["result"].as_str()
                {
                    answer = text.to_owned();
                    let _ = tx.send(Event::Log(text.into()));
                }
                continue;
            }
            let msg = match v["type"].as_str() {
                Some("item.completed") if v["item"]["type"] == "agent_message" => {
                    answer = v["item"]["text"].as_str().unwrap_or_default().to_owned();
                    Some(answer.as_str())
                }
                Some("error" | "turn.failed") => {
                    let _ = tx.send(Event::Notice(crate::Notice::error(
                        "Agent request failed",
                        line.clone(),
                    )));
                    None
                }
                _ => None,
            };
            if let Some(m) = msg {
                let _ = tx.send(Event::Log(m.into()));
            }
        }
    }
    let status = child.wait()?;
    sent?;
    if !status.success() {
        let details = std::fs::read_to_string(diagnostics).unwrap_or_default();
        anyhow::bail!("Agent exited with {status}\n{details}");
    }
    Ok(answer)
}
pub fn stats(tx: Sender<Event>) {
    while let Ok(ps) =
        run(Command::new("ps").args(["-p", &std::process::id().to_string(), "-o", "%cpu=,rss="]))
    {
        let ps = String::from_utf8_lossy(&ps);
        let mut fields = ps.split_whitespace();
        let cpu = fields.next().unwrap_or("–");
        let mb = fields
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            / 1024;
        let gpu = run(Command::new("ioreg").args(["-r", "-c", "IOAccelerator", "-l"]))
            .unwrap_or_default();
        let gpu = String::from_utf8_lossy(&gpu);
        let pct = gpu
            .split_once("\"Device Utilization %\"=")
            .map(|(_, s)| s.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("–"))
            .unwrap_or("–");
        if tx
            .send(Event::Stats(format!(
                "CPU {cpu}%    {mb} MB    GPU system {pct}%"
            )))
            .is_err()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

#[test]
#[ignore = "Uses the signed-in Codex CLI and sends a synthetic prompt"]
fn live_codex() {
    let (tx, rx) = std::sync::mpsc::channel();
    agent(
        false,
        "No tools. Answer only with the word READY.".into(),
        &tx,
    )
    .unwrap();
    let lines: Vec<_> = rx
        .try_iter()
        .filter_map(|e| match e {
            Event::Log(s) => Some(s),
            _ => None,
        })
        .collect();
    assert!(lines.iter().any(|s| s.contains("READY")), "{lines:?}");
}

#[test]
#[ignore = "Uses the signed-in Claude CLI and sends a synthetic prompt"]
fn live_claude() {
    let (tx, rx) = std::sync::mpsc::channel();
    agent(
        true,
        "No tools. Answer only with the word READY.".into(),
        &tx,
    )
    .unwrap();
    let text: String = rx
        .try_iter()
        .filter_map(|e| match e {
            Event::Delta(s) => Some(s),
            _ => None,
        })
        .collect();
    assert!(text.contains("READY"));
}

fn claude_message(prompt: &str, pngs: &[Vec<u8>]) -> String {
    use base64::Engine;
    let mut content:Vec<_>=pngs.iter().map(|png|serde_json::json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":base64::engine::general_purpose::STANDARD.encode(png)}})).collect();
    content.push(serde_json::json!({"type":"text","text":prompt}));
    serde_json::json!({"type":"user","message":{"role":"user","content":content}}).to_string()
        + "\n"
}

#[test]
fn image_message_preserves_prompt() {
    let input = claude_message("Aquí\n**zoom**", &[b"abc".to_vec(), b"def".to_vec()]);
    assert_eq!(input.lines().count(), 1);
    let parsed: serde_json::Value = serde_json::from_str(&input).unwrap();
    assert_eq!(parsed["message"]["content"][0]["source"]["data"], "YWJj");
    assert_eq!(parsed["message"]["content"][1]["source"]["data"], "ZGVm");
    assert_eq!(parsed["message"]["content"][2]["text"], "Aquí\n**zoom**");
}
