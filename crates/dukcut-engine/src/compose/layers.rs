//! Lossless scene layers, before clip placement, grading, transitions or titles.
//! A missing, incomplete or damaged entry always falls back to drawing.
use dukcut_render::text::Sprite;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone)]
pub(crate) struct LayerCache {
    dir: PathBuf,
    remaining: Arc<AtomicU64>,
    hits: Arc<AtomicU64>,
}

impl LayerCache {
    pub fn new(dir: &Path, limit: u64) -> Self {
        // Bound new writes even on a long render interrupted before cache pruning.
        Self {
            dir: dir.to_owned(),
            hits: Default::default(),
            remaining: Arc::new(AtomicU64::new(limit / 2)),
        }
    }

    pub fn hits(&self) -> u64 {
        self.hits.load(Ordering::Relaxed)
    }

    pub fn sprite(&self, id: &str, size: (u32, u32), draw: impl FnOnce() -> Sprite) -> Sprite {
        let path = self.dir.join(format!("{id}.layer"));
        if let Ok(file) = File::open(&path) {
            if let Ok(sprite) = restore(file, size) {
                if let Ok(file) = File::options().write(true).open(&path) {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
                self.hits.fetch_add(1, Ordering::Relaxed);
                return sprite;
            }
            let _ = fs::remove_file(&path);
        }
        let sprite = draw();
        if self.remaining.load(Ordering::Relaxed) > 0 {
            let _ = self.store(&path, &sprite);
        }
        sprite
    }

    fn store(&self, path: &Path, sprite: &Sprite) -> io::Result<()> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let layer = sprite.layer();
        let [y, u, v] = layer.planes;
        let Some((alpha, _)) = layer.alpha else {
            return Ok(());
        };
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        let mut crc = crc32fast::Hasher::new();
        for plane in [y, u, v, alpha] {
            encoder.write_all(plane)?;
            crc.update(plane);
        }
        let mut data = encoder.finish()?;
        data.extend(crc.finalize().to_le_bytes());
        let bytes = data.len() as u64;
        if self
            .remaining
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_sub(bytes)
            })
            .is_err()
        {
            return Ok(());
        }
        let draft = path.with_extension(format!(
            "{}.{}.part.layer",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = File::create_new(&draft)?;
        let result = file.write_all(&data);
        drop(file);
        let result = result.and_then(|_| fs::rename(&draft, path));
        if result.is_err() {
            let _ = fs::remove_file(draft);
        }
        result
    }
}

fn restore(file: File, (w, h): (u32, u32)) -> io::Result<Sprite> {
    let n = w as usize * h as usize;
    let mut decoder = ZlibDecoder::new(file);
    let mut planes = [vec![0; n], vec![0; n / 4], vec![0; n / 4]];
    let mut alpha = vec![0; n];
    let mut crc = crc32fast::Hasher::new();
    for plane in planes.iter_mut().chain([&mut alpha]) {
        decoder.read_exact(plane)?;
        crc.update(plane);
    }
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    if decoder.read(&mut [0])? != 0 {
        return Err(invalid());
    }
    let offset = decoder.total_in();
    let mut file = decoder.into_inner();
    use std::io::{Seek, SeekFrom};
    if file.metadata()?.len() != offset + 4 {
        return Err(invalid());
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut check = [0; 4];
    file.read_exact(&mut check)?;
    if check != crc.finalize().to_le_bytes() {
        return Err(invalid());
    }
    Sprite::try_from_planes(w, h, planes, alpha).ok_or_else(invalid)
}
