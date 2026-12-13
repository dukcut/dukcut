//! Radiance RGBE panoramas, standard -Y +X orientation.
use anyhow::{Context, Result, ensure};
use dukcut_core::timeline::{EnvironmentMap, RadianceLevel};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    path::Path,
};

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, tail) = bytes.split_at_checked(n).context("truncated RGBE data")?;
    *bytes = tail;
    Ok(head)
}
fn line<'a>(bytes: &mut &'a [u8]) -> Result<&'a str> {
    let len = bytes
        .iter()
        .take(4096)
        .position(|&b| b == b'\n')
        .context("invalid HDR header")?;
    Ok(std::str::from_utf8(take(bytes, len + 1)?)?.trim())
}
fn decode(mut data: &[u8]) -> Result<RadianceLevel> {
    ensure!(
        matches!(line(&mut data)?, "#?RADIANCE" | "#?RGBE"),
        "expected Radiance HDR"
    );
    let mut rgbe = false;
    loop {
        let field = line(&mut data)?;
        if field.is_empty() {
            break;
        }
        rgbe |= field == "FORMAT=32-bit_rle_rgbe";
    }
    ensure!(rgbe, "expected FORMAT=32-bit_rle_rgbe");
    let mut size = line(&mut data)?.split_whitespace();
    ensure!(size.next() == Some("-Y"), "expected -Y +X panorama");
    let height: usize = size.next().context("missing height")?.parse()?;
    ensure!(size.next() == Some("+X"), "expected -Y +X panorama");
    let width: usize = size.next().context("missing width")?.parse()?;
    ensure!(
        size.next().is_none()
            && (1..=16384).contains(&width)
            && (1..=16384).contains(&height)
            && width * height <= 16_777_216,
        "invalid HDR size or over 16 megapixels"
    );
    let mut row = vec![[0u8; 4]; width];
    let mut rgb = Vec::new();
    for _ in 0..height {
        if width >= 8 && matches!(data, [2, 2, 0..=127, _, ..]) {
            let header = take(&mut data, 4)?;
            ensure!(
                usize::from(u16::from_be_bytes([header[2], header[3]])) == width,
                "wrong HDR scanline width"
            );
            for channel in 0..4 {
                let mut x = 0;
                while x < width {
                    let code = take(&mut data, 1)?[0] as usize;
                    let n = if code > 128 { code - 128 } else { code };
                    ensure!(n > 0 && x + n <= width, "invalid HDR run length");
                    let values = take(&mut data, if code > 128 { 1 } else { n })?;
                    for (i, p) in row[x..x + n].iter_mut().enumerate() {
                        p[channel] = values[if code > 128 { 0 } else { i }];
                    }
                    x += n;
                }
            }
        } else {
            for p in &mut row {
                p.copy_from_slice(take(&mut data, 4)?);
                ensure!(
                    p[..3] != [1, 1, 1],
                    "legacy RGBE repeat codes are unsupported"
                );
            }
        }
        for &[r, g, b, e] in &row {
            let scale = if e == 0 {
                0.
            } else {
                2f32.powi(i32::from(e) - 136)
            };
            rgb.push([r, g, b].map(|v| (f32::from(v) * scale).min(65504.)));
        }
    }
    Ok(RadianceLevel { width, height, rgb })
}

pub(super) fn load(path: &Path) -> Result<EnvironmentMap> {
    let mut bytes = Vec::new();
    let limit = 96 * 1024 * 1024;
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "HDR exceeds 96 MiB");
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    let mut levels = vec![decode(&bytes)?];
    drop(bytes);
    while let Some(src) = levels.last() {
        if src.width == 1 && src.height == 1 {
            break;
        }
        let width = src.width.div_ceil(2);
        let height = src.height.div_ceil(2);
        let mut rgb = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let at = |i: usize, j: usize| {
                    src.rgb[j.min(src.height - 1) * src.width + i.min(src.width - 1)]
                };
                let (i, j) = (x * 2, y * 2);
                let block = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)];
                rgb.push(std::array::from_fn(|c| {
                    block.iter().map(|p| p[c]).sum::<f32>() * 0.25
                }));
            }
        }
        levels.push(RadianceLevel { width, height, rgb });
    }
    Ok(EnvironmentMap {
        path: path.to_owned(),
        digest: hash.finish(),
        levels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radiance_runs_literals_and_truncation() {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 8\n".to_vec();
        bytes.extend([
            2, 2, 0, 8, 136, 128, 8, 0, 1, 2, 3, 4, 5, 6, 7, 136, 0, 136, 131,
        ]);
        assert_eq!(decode(&bytes).unwrap().rgb[4], [4., 0.125, 0.]);
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n]).is_err());
        }
        let end = bytes.len() - 2;
        bytes[end] = 137;
        assert!(decode(&bytes).is_err());
    }
}
