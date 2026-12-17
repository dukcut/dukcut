use crate::{Note, review};
use anyhow::{Result, ensure};
use resvg::tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};
use std::path::{Path, PathBuf};

pub struct Frame {
    pub time: f64,
    marks: Vec<Note>,
}
impl Frame {
    pub fn select(notes: &[Note], duration: f64, fps: f64) -> Option<Self> {
        let index = |n: &Note| {
            (n.time * fps)
                .floor()
                .min((duration * fps).ceil() - 1.)
                .max(0.)
        };
        let last = index(notes.iter().rev().find(|n| !n.resolved)?);
        let marks = notes
            .iter()
            .filter(|n| !n.resolved && index(n) == last)
            .cloned()
            .collect();
        Some(Self {
            time: last / fps,
            marks,
        })
    }
    pub fn render(
        &self,
        project: &Path,
        revision: &str,
        out: &Path,
        width: u32,
    ) -> Result<Option<PathBuf>> {
        review::run(
            review::cli()
                .arg("frame")
                .arg(project)
                .arg("--at")
                .arg(self.time.to_string())
                .arg("--width")
                .arg(width.to_string())
                .arg("-o")
                .arg(out),
        )?;
        ensure!(
            dukcut_core::sha256::hex(&std::fs::read(project)?) == revision,
            "Project changed. Reload first."
        );
        let mut image = image::open(out)?.into_rgba8();
        let (w, h) = image.dimensions();
        // Preserve a clean detail before painting the annotation.
        let mut crop = None;
        if let Some(mark) = self.marks.last() {
            let [a, b, c, d] = mark.rect;
            if c > a && d > b && mark.points.len() > 1 {
                let x = ((a * w as f32).floor() as u32).min(w - 1);
                let y = ((b * h as f32).floor() as u32).min(h - 1);
                let right = ((c * w as f32).ceil() as u32).clamp(x + 1, w);
                let bottom = ((d * h as f32).ceil() as u32).clamp(y + 1, h);
                let file = out.with_extension("crop.png");
                image::imageops::crop_imm(&image, x, y, right - x, bottom - y)
                    .to_image()
                    .save(&file)?;
                crop = Some(file);
            }
        }
        let mut canvas = PixmapMut::from_bytes(image.as_mut(), w, h).unwrap();
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 54, 44, 255);
        let stroke = Stroke {
            width: 3.,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let (w, h) = (w as f32, h as f32);
        for note in &self.marks {
            let mut path = PathBuilder::new();
            if let Some([x, y]) = note.points.first() {
                path.move_to(x * w, y * h);
                for [a, b] in &note.points[1..] {
                    path.line_to(a * w, b * h);
                }
                if note.points.len() == 1 {
                    path.push_circle(x * w, y * h, 7.);
                }
            } else {
                let [a, b, c, d] = note.rect;
                path.move_to(a * w, b * h);
                path.line_to(c * w, b * h);
                path.line_to(c * w, d * h);
                path.line_to(a * w, d * h);
                path.close();
            }
            if let Some(p) = path.finish() {
                canvas.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
            }
        }
        image.save(out)?;
        Ok(crop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_active_frame() {
        let mut notes = vec![
            Note::new(0., [0.; 4]),
            Note::new(0.98, [0.; 4]),
            Note::new(1., [0.; 4]),
        ];
        assert_eq!(Frame::select(&notes, 1., 30.).unwrap().marks.len(), 2);
        for n in &mut notes {
            n.resolved = true;
        }
        assert!(Frame::select(&notes, 1., 30.).is_none());
    }
    #[test]
    #[ignore = "Requires DukCut CLI"]
    fn annotated_png() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = crate::session::init(&tmp.path().join("test"))?;
        let out = tmp.path().join("marks.png");
        let mut mark = Note::new(0.5, [0.1, 0.2, 0.1, 0.2]);
        mark.trace([0.1, 0.2]);
        mark.trace([0.4, 0.2]);
        mark.trace([0.4, 0.5]);
        let frame = Frame::select(&[mark], 3., 30.).unwrap();
        let crop = frame.render(
            &path,
            &dukcut_core::sha256::hex(&std::fs::read(&path)?),
            &out,
            320,
        )?;
        assert_eq!(image::image_dimensions(crop.unwrap())?, (96, 54));
        let png = image::open(out)?.into_rgba8();
        assert_eq!(png.dimensions(), (320, 180));
        assert_eq!(png.get_pixel(64, 36).0, [255, 54, 44, 255]);
        Ok(())
    }
}
