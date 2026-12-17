//! Main-thread owner of an AppKit scroll view attached to GPUI's host view.
use gpui::{prelude::*, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ffi::{CStr, c_char, c_void},
    rc::Rc,
};
type View = *mut c_void;
unsafe extern "C" {
    fn duk_new(host: View, note: bool) -> View;
    fn duk_drop(v: View);
    fn duk_layout(v: View, x: f64, y: f64, w: f64, h: f64, focus: bool, color: u32);
    fn duk_focused(v: View) -> bool;
    fn duk_blur(v: View, hide: bool);
    fn duk_command(v: View) -> i32;
    fn duk_get(v: View) -> *const c_char;
    fn duk_set(v: View, text: *const u8, len: usize);
}
pub struct Composer(View);
impl Drop for Composer {
    fn drop(&mut self) {
        unsafe { duk_drop(self.0) }
    }
}
impl Composer {
    pub fn new(window: &Window, note: bool) -> Rc<Self> {
        let RawWindowHandle::AppKit(host) =
            HasWindowHandle::window_handle(window).unwrap().as_raw()
        else {
            unreachable!()
        };
        Rc::new(Self(unsafe { duk_new(host.ns_view.as_ptr(), note) }))
    }
    pub fn text(&self) -> String {
        unsafe { CStr::from_ptr(duk_get(self.0)) }
            .to_string_lossy()
            .into_owned()
    }
    pub fn set(&self, text: &str) {
        unsafe { duk_set(self.0, text.as_ptr(), text.len()) }
    }
    pub fn blur(&self, hide: bool) {
        unsafe { duk_blur(self.0, hide) }
    }
    pub fn focused(&self) -> bool {
        unsafe { duk_focused(self.0) }
    }
    pub fn command(&self) -> i32 {
        unsafe { duk_command(self.0) }
    }
    pub fn element(self: Rc<Self>, focus: bool, t: crate::theme::Palette, height: f32) -> Div {
        div()
            .bg(rgb(t.raised))
            .border_1()
            .border_color(rgb(if focus || self.focused() {
                t.accent
            } else {
                t.line
            }))
            .rounded_md()
            .h(px(height))
            .flex_shrink_0()
            .p_1()
            .child(
                canvas(
                    |_, _, _| {},
                    move |b, _, _, _| {
                        let pt = |x: Pixels| f32::from(x) as f64;
                        unsafe {
                            duk_layout(
                                self.0,
                                pt(b.origin.x),
                                pt(b.origin.y),
                                pt(b.size.width),
                                pt(b.size.height),
                                focus,
                                t.fg,
                            )
                        }
                    },
                )
                .size_full(),
            )
    }
}
#[cfg(feature = "review-smoke")]
impl Composer {
    pub fn click(&self, x: f32, y: f32) {
        self.pointer(x, y, 0);
        self.pointer(x, y, 2);
    }
    pub fn pointer(&self, x: f32, y: f32, kind: i32) {
        unsafe extern "C" {
            fn duk_pointer(view: View, x: f64, y: f64, kind: i32);
        }
        unsafe { duk_pointer(self.0, x.into(), y.into(), kind) }
    }
    pub fn filter_test(&self) {
        unsafe extern "C" {
            fn duk_filter_test(view: View);
        }
        unsafe { duk_filter_test(self.0) }
    }
    pub fn typing_test(&self) {
        unsafe extern "C" {
            fn duk_typing_test(view: View);
        }
        unsafe { duk_typing_test(self.0) }
    }
    pub fn typing_done(&self) -> bool {
        unsafe extern "C" {
            fn duk_typing_done() -> bool;
        }
        unsafe { duk_typing_done() }
    }
    pub fn exercise(&self) {
        unsafe extern "C" {
            fn duk_exercise(view: View);
        }
        unsafe { duk_exercise(self.0) }
    }
}
