use anyhow::{Result, ensure};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::Sender,
};
pub enum Event {
    Exported(PathBuf),
    Ready(PathBuf),
    Review(crate::review::Proposal),
    Info(String),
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
pub fn preview(project: &Path, dir: &Path, duration: f64, tx: &Sender<Event>) -> Result<()> {
    let movie = dir.join("preview.mp4");
    let report = crate::review::run(
        crate::review::cli()
            .arg("render")
            .arg(project)
            .args([
                "--codec",
                "h264",
                "--preset",
                "ultrafast",
                "--keyint",
                "15",
                "-o",
            ])
            .arg(&movie),
    )?;
    tx.send(Event::Info(format!(
        "Preview  ·  {} frames rendered   /   {} reused",
        report["encoded_frames"], report["cached_frames"]
    )))?;
    tx.send(Event::Ready(movie.clone()))?;
    let count = (duration * 2.).ceil().clamp(1., 96.) as usize;
    let filter = format!(
        "fps={}:round=up,scale=100:54:force_original_aspect_ratio=decrease,pad=100:54:(ow-iw)/2:(oh-ih)/2",
        count as f64 / duration
    );
    run(Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&movie)
        .args(["-vf", &filter, "-frames:v", &count.to_string()])
        .arg(dir.join("%d.jpg")))?;
    let images = (1..=count)
        .map(|i| dir.join(format!("{i}.jpg")))
        .take_while(|p| p.exists())
        .collect();
    tx.send(Event::Strip(images, vec![]))?;
    let audio = run(Command::new("ffprobe")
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
        .arg(&movie))?;
    if audio.is_empty() {
        return Ok(());
    }
    // Reduce PCM as it arrives, keeping memory independent of the movie length.
    let mut child = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(movie)
        .args(["-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut peaks = vec![0f32; 4096];
    let mut input = BufReader::new(child.stdout.take().unwrap());
    let mut sample = [0; 2];
    let mut n = 0usize;
    use std::io::Read;
    while input.read_exact(&mut sample).is_ok() {
        let i = ((n as f64 * 4096. / (8000. * duration)) as usize).min(4095);
        peaks[i] = peaks[i].max(i16::from_le_bytes(sample).unsigned_abs() as f32 / 32768.);
        n += 1;
    }
    ensure!(child.wait()?.success(), "Could not decode waveform");
    tx.send(Event::Strip(vec![], peaks))?;
    Ok(())
}
pub fn agent(claude: bool, prompt: String, tx: &Sender<Event>) -> Result<String> {
    let mut answer = String::new();
    let dir = tempfile::tempdir()?;
    let mut command = if claude {
        Command::new("claude")
    } else {
        Command::new("codex")
    };
    if claude {
        command.args([
            "-p",
            "--verbose",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--no-session-persistence",
            "--tools",
            "",
        ]);
    } else {
        command.args([
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--json",
            "-",
        ]);
    }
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
                if let Some(text) = v.pointer("/event/delta/text").and_then(|v| v.as_str()) {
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
                Some("turn.started") => Some("Thinking…"),
                Some("item.started") => v["item"]["type"].as_str(),
                Some("item.completed") if v["item"]["type"] == "agent_message" => {
                    answer = v["item"]["text"].as_str().unwrap_or_default().to_owned();
                    Some(answer.as_str())
                }
                Some("error") => v["message"].as_str(),
                Some("turn.failed") => v["error"]["message"].as_str(),
                _ => None,
            };
            if let Some(m) = msg {
                let _ = tx.send(Event::Log(m.into()));
            }
        }
    }
    let status = child.wait()?;
    sent?;
    ensure!(status.success(), "Agent exited with {status}");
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
    assert!(
        lines.len() > 1 && lines.iter().any(|s| s.contains("READY")),
        "{lines:?}"
    );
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
