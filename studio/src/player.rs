//! Main-thread AVFoundation bridge. AVPlayer owns the audio clock and decoder.
use core_foundation::base::TCFType;
use core_video::pixel_buffer::{
    CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange as FORMAT,
};
use objc::{class, msg_send, runtime::Object, sel, sel_impl};
use std::{ffi::CString, path::Path};
type Id = *mut Object;
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: Id;
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Time {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}
fn time(seconds: f64) -> Time {
    Time {
        value: (seconds * 60000.).round() as i64,
        scale: 60000,
        flags: 1,
        epoch: 0,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TimeRange {
    start: Time,
    duration: Time,
}

fn url(path: &Path) -> Id {
    unsafe {
        let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        let string: Id = msg_send![class!(NSString),stringWithUTF8String:name.as_ptr()];
        msg_send![class!(NSURL),fileURLWithPath:string]
    }
}
pub struct Player {
    player: Id,
    output: Id,
    pub origin: f64,
    pub displayed: f64,
    pub frame: Option<CVPixelBuffer>,
    pub position: f64,
    pub playing: bool,
}
impl Player {
    pub fn new(path: &Path) -> Self {
        unsafe { Self::from_item(msg_send![class!(AVPlayerItem),playerItemWithURL:url(path)]) }
    }
    pub fn direct(cuts: &[crate::live::Cut]) -> Option<Self> {
        // AVMutableComposition retains the source segments and uses one
        // continuous audio clock across edits. CMTimeRange is two CMTimes.
        unsafe {
            let composition: Id = msg_send![class!(AVMutableComposition), composition];
            for cut in cuts {
                let asset: Id = msg_send![class!(AVURLAsset),URLAssetWithURL:url(&cut.file) options:std::ptr::null_mut::<Object>()];
                let range = TimeRange {
                    start: time(cut.source),
                    duration: time(cut.duration),
                };
                let ok: objc::runtime::BOOL = msg_send![composition,insertTimeRange:range ofAsset:asset atTime:time(cut.start) error:std::ptr::null_mut::<Id>()];
                if ok == objc::runtime::NO {
                    return None;
                }
            }
            let item: Id = msg_send![class!(AVPlayerItem),playerItemWithAsset:composition];
            if item.is_null() {
                return None;
            }
            Some(Self::from_item(item))
        }
    }
    fn from_item(item: Id) -> Self {
        // init returns +1. The player retains its item and the item its output.
        unsafe {
            let fmt: Id = msg_send![class!(NSNumber),numberWithUnsignedInt:FORMAT];
            let attrs: Id = msg_send![class!(NSDictionary),dictionaryWithObject:fmt forKey:kCVPixelBufferPixelFormatTypeKey];
            let output: Id = msg_send![class!(AVPlayerItemVideoOutput), alloc];
            let output: Id = msg_send![output,initWithPixelBufferAttributes:attrs];
            let _: () = msg_send![item,addOutput:output];
            let player: Id = msg_send![class!(AVPlayer), alloc];
            let player: Id = msg_send![player,initWithPlayerItem:item];
            Self {
                player,
                output,
                origin: 0.,
                displayed: 0.,
                frame: None,
                position: 0.,
                playing: false,
            }
        }
    }
    pub fn play(&mut self, on: bool) {
        self.playing = on;
        unsafe {
            let _: () = msg_send![self.player,setRate:if on{1f32}else{0f32}];
        }
    }
    pub fn seek(&mut self, t: f64) {
        self.play(false);
        self.position = t;
        unsafe {
            let _: () = msg_send![self.player,seekToTime:time((t-self.origin).max(0.)) toleranceBefore:time(0.) toleranceAfter:time(0.)];
        }
    }
    pub fn poll(&mut self) -> Result<bool, &'static str> {
        unsafe {
            let item: Id = msg_send![self.player, currentItem];
            let status: isize = msg_send![item, status];
            if status == 2 {
                return Err("AVPlayer could not decode the preview");
            }
            if status != 1 {
                return Ok(false);
            }
            let now: Time = msg_send![self.player, currentTime];
            if now.scale <= 0 {
                return Ok(false);
            }
            if self.playing {
                self.position = self.origin + now.value as f64 / now.scale as f64;
                let rate: f32 = msg_send![self.player, rate];
                self.playing = rate > 0.;
            }
            let fresh: objc::runtime::BOOL =
                msg_send![self.output,hasNewPixelBufferForItemTime:now];
            if fresh == objc::runtime::NO {
                return Ok(false);
            }
            let mut display = time(0.);
            let raw: Id = msg_send![self.output,copyPixelBufferForItemTime:now itemTimeForDisplay:&mut display as *mut Time];
            if raw.is_null() {
                return Ok(false);
            }
            // copyPixelBuffer transfers ownership. GPUI Metal requires full-range NV12.
            let frame = CVPixelBuffer::wrap_under_create_rule(raw.cast());
            if frame.get_pixel_format() != FORMAT {
                return Err("Unexpected pixel format");
            }
            self.displayed = self.origin + display.value as f64 / display.scale as f64;
            self.frame = Some(frame);
            Ok(true)
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.play(false);
        unsafe {
            let _: () = msg_send![self.player, release];
            let _: () = msg_send![self.output, release];
        }
    }
}
