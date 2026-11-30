//! The machine's hardware video encoders: which FFmpeg encoder each family
//! has for each codec, and whether it can actually be opened here.
//!
//! An encoder compiled into FFmpeg says nothing about the hardware: NVENC
//! needs an NVIDIA GPU and its driver, Quick Sync an Intel GPU and its
//! runtime. So availability is found by encoding one frame, at the size the
//! render asks for, and remembered for the rest of the run.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use ffmpeg_next as ffmpeg;

use crate::format::VideoCodec;

/// A family of hardware encoders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hardware {
    /// Apple's, on macOS.
    VideoToolbox,
    /// NVIDIA's.
    Nvenc,
    /// Intel Quick Sync Video.
    Qsv,
}

/// In the order `--encoder auto` tries them.
pub const HARDWARE: [Hardware; 3] = [Hardware::VideoToolbox, Hardware::Nvenc, Hardware::Qsv];

impl Hardware {
    /// The name `--encoder` takes.
    pub fn name(self) -> &'static str {
        match self {
            Hardware::VideoToolbox => "videotoolbox",
            Hardware::Nvenc => "nvenc",
            Hardware::Qsv => "qsv",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        HARDWARE.into_iter().find(|h| h.name() == name)
    }

    /// What it takes besides an FFmpeg built with it.
    pub fn needs(self) -> &'static str {
        match self {
            // FFmpeg's VideoToolbox takes a constant quality only there.
            Hardware::VideoToolbox => "a Mac, with Apple silicon for H.264 and HEVC",
            Hardware::Nvenc => "an NVIDIA GPU and its driver",
            Hardware::Qsv => "an Intel GPU with Quick Sync and its oneVPL runtime",
        }
    }

    /// The FFmpeg encoder of this family for `codec`, if it has one.
    pub fn encoder(self, codec: VideoCodec) -> Option<&'static str> {
        use Hardware::*;
        use VideoCodec::*;
        Some(match (self, codec) {
            (VideoToolbox, H264) => "h264_videotoolbox",
            (VideoToolbox, Hevc) => "hevc_videotoolbox",
            (VideoToolbox, ProRes) => "prores_videotoolbox",
            (Nvenc, H264) => "h264_nvenc",
            (Nvenc, Hevc) => "hevc_nvenc",
            (Nvenc, Av1) => "av1_nvenc",
            (Qsv, H264) => "h264_qsv",
            (Qsv, Hevc) => "hevc_qsv",
            (Qsv, Av1) => "av1_qsv",
            _ => return None,
        })
    }
}

impl fmt::Display for Hardware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What `--encoder` asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EncoderChoice {
    /// The software encoder: reproducible, and what every render uses
    /// unless told otherwise.
    #[default]
    Software,
    /// The first hardware family that opens, or software if none does.
    Auto,
    /// This family, or an error.
    Hardware(Hardware),
}

impl EncoderChoice {
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "software" => Some(EncoderChoice::Software),
            "auto" => Some(EncoderChoice::Auto),
            other => Hardware::parse(other).map(EncoderChoice::Hardware),
        }
    }
}

/// The encoder a render settled on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenEncoder {
    /// `None` for the software encoder.
    pub hardware: Option<Hardware>,
    /// The FFmpeg encoder's name, e.g. `libx264` or `h264_nvenc`.
    pub encoder: &'static str,
    /// Why this one, when it is not what a plain render uses.
    pub note: Option<String>,
}

/// One row of [`hardware_encoders`].
#[derive(Clone, Debug)]
pub struct EncoderStatus {
    pub codec: VideoCodec,
    pub hardware: Hardware,
    pub encoder: &'static str,
    pub available: bool,
    /// Why it is not available; `None` when it is.
    pub reason: Option<String>,
}

/// What [`probe_hardware`] found, by encoder and size.
type Probed = HashMap<(&'static str, u32, u32), Result<(), String>>;

/// Whether `hardware`'s encoder for `codec` encodes a frame of this size
/// here: `Err` says why not. Asked once per encoder and size in a run.
pub fn probe_hardware(
    codec: VideoCodec,
    hardware: Hardware,
    width: u32,
    height: u32,
) -> Result<&'static str, String> {
    let Some(encoder) = hardware.encoder(codec) else {
        return Err(format!("{hardware} has no {codec} encoder"));
    };
    static SEEN: Mutex<Option<Probed>> = Mutex::new(None);
    if let Some(seen) = SEEN
        .lock()
        .unwrap()
        .get_or_insert_default()
        .get(&(encoder, width, height))
    {
        return seen.clone().map(|()| encoder);
    }
    crate::init();
    let found = if ffmpeg::encoder::find_by_name(encoder).is_none() {
        Err(format!("{encoder} is not in this dukcut's FFmpeg"))
    } else {
        crate::writer::try_encode(codec, hardware, width, height)
            .map_err(|error| format!("{error:#}; it needs {}", hardware.needs()))
    };
    SEEN.lock()
        .unwrap()
        .get_or_insert_default()
        .insert((encoder, width, height), found.clone());
    found.map(|()| encoder)
}

/// Every hardware encoder dukcut knows, with whether it opens here at
/// `width`×`height`.
pub fn hardware_encoders(width: u32, height: u32) -> Vec<EncoderStatus> {
    let codecs = [
        VideoCodec::H264,
        VideoCodec::Hevc,
        VideoCodec::ProRes,
        VideoCodec::Av1,
    ];
    let mut rows = Vec::new();
    for codec in codecs {
        for hardware in HARDWARE {
            let Some(encoder) = hardware.encoder(codec) else {
                continue;
            };
            let found = probe_hardware(codec, hardware, width, height);
            rows.push(EncoderStatus {
                codec,
                hardware,
                encoder,
                available: found.is_ok(),
                reason: found.err(),
            });
        }
    }
    rows
}

/// Settles which encoder writes `codec` at this size for `choice`. An
/// explicitly named family that cannot be opened is an error saying what
/// this machine has instead.
pub fn choose_encoder(
    choice: EncoderChoice,
    codec: VideoCodec,
    width: u32,
    height: u32,
) -> anyhow::Result<ChosenEncoder> {
    let software = || {
        codec
            .encoder()
            .ok_or_else(|| anyhow::anyhow!("this dukcut's FFmpeg has no {codec} encoder"))
    };
    match choice {
        EncoderChoice::Software => Ok(ChosenEncoder {
            hardware: None,
            encoder: software()?,
            note: None,
        }),
        EncoderChoice::Hardware(hardware) => match probe_hardware(codec, hardware, width, height) {
            Ok(encoder) => Ok(ChosenEncoder {
                hardware: Some(hardware),
                encoder,
                note: Some(hardware_note(encoder)),
            }),
            Err(reason) => {
                let here: Vec<String> = HARDWARE
                    .into_iter()
                    .filter(|h| probe_hardware(codec, *h, width, height).is_ok())
                    .map(|h| h.name().to_string())
                    .collect();
                let here = match here.is_empty() {
                    true => format!("no hardware encoder for {codec} opens here"),
                    false => format!("for {codec} this machine has {}", here.join(", ")),
                };
                anyhow::bail!(
                    "--encoder {hardware} cannot encode {codec}: {reason}; {here}. \
                         Use --encoder auto to fall back to software, or see dukcut encoders"
                )
            }
        },
        EncoderChoice::Auto => {
            let mut tried = Vec::new();
            for hardware in HARDWARE {
                if hardware.encoder(codec).is_none() {
                    continue;
                }
                match probe_hardware(codec, hardware, width, height) {
                    Ok(encoder) => {
                        return Ok(ChosenEncoder {
                            hardware: Some(hardware),
                            encoder,
                            note: Some(hardware_note(encoder)),
                        });
                    }
                    Err(reason) => tried.push(format!("{hardware}: {reason}")),
                }
            }
            let encoder = software()?;
            let why = match tried.is_empty() {
                true => format!("no hardware encoder writes {codec}"),
                false => format!(
                    "no hardware encoder for {codec} opened ({})",
                    tried.join("; ")
                ),
            };
            Ok(ChosenEncoder {
                hardware: None,
                encoder,
                note: Some(format!("{why}; encoded with {encoder} in software")),
            })
        }
    }
}

fn hardware_note(encoder: &str) -> String {
    format!(
        "encoded with {encoder} in hardware, in one pass: no cached pieces, \
         no copy from the sources, and bytes that differ from machine to machine"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_maps_the_codecs_it_has() {
        let table: Vec<(VideoCodec, Hardware, &str)> = [
            VideoCodec::H264,
            VideoCodec::Hevc,
            VideoCodec::ProRes,
            VideoCodec::Vp9,
            VideoCodec::Av1,
            VideoCodec::Gif,
        ]
        .into_iter()
        .flat_map(|c| HARDWARE.map(|h| (c, h)))
        .filter_map(|(c, h)| h.encoder(c).map(|e| (c, h, e)))
        .collect();
        let names: Vec<&str> = table.iter().map(|(_, _, e)| *e).collect();
        assert_eq!(
            names,
            [
                "h264_videotoolbox",
                "h264_nvenc",
                "h264_qsv",
                "hevc_videotoolbox",
                "hevc_nvenc",
                "hevc_qsv",
                "prores_videotoolbox",
                "av1_nvenc",
                "av1_qsv",
            ]
        );
        // Each name starts with the codec FFmpeg knows it by.
        for (codec, _, encoder) in table {
            let found = ffmpeg::encoder::find_by_name(encoder);
            if let Some(found) = found {
                let expected = match codec {
                    VideoCodec::H264 => ffmpeg::codec::Id::H264,
                    VideoCodec::Hevc => ffmpeg::codec::Id::HEVC,
                    VideoCodec::ProRes => ffmpeg::codec::Id::PRORES,
                    _ => ffmpeg::codec::Id::AV1,
                };
                assert_eq!(found.id(), expected, "{encoder}");
            }
        }
    }

    #[test]
    fn choices_parse() {
        assert_eq!(EncoderChoice::parse("auto"), Some(EncoderChoice::Auto));
        assert_eq!(
            EncoderChoice::parse("Software"),
            Some(EncoderChoice::Software)
        );
        assert_eq!(
            EncoderChoice::parse("nvenc"),
            Some(EncoderChoice::Hardware(Hardware::Nvenc))
        );
        assert_eq!(EncoderChoice::parse("vaapi"), None);
        assert_eq!(EncoderChoice::parse("cuda"), None);
    }

    #[test]
    fn a_family_without_the_codec_is_refused_before_probing() {
        let error = probe_hardware(VideoCodec::Vp9, Hardware::Nvenc, 64, 36).unwrap_err();
        assert_eq!(error, "nvenc has no vp9 encoder");
        let error = choose_encoder(
            EncoderChoice::Hardware(Hardware::Qsv),
            VideoCodec::ProRes,
            64,
            36,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("qsv has no prores encoder"), "{error}");
    }
}
