use crate::Run;
use slint::{Image, ModelRc};
use unicode_segmentation::UnicodeSegmentation;

pub fn clean(value: &str) -> String {
    value
        .replace(['—', '–'], "-")
        .replace(['·', '•', '/', '|'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(target_os = "macos")]
fn emoji(cluster: &str) -> Option<Image> {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn render_apple_emoji(text: *const c_char, buf: *mut u8, side: usize) -> bool;
    }
    let s = CString::new(cluster).ok()?;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(36, 36);
    // The string and the 36 x 36 RGBA allocation stay alive for the synchronous draw.
    if unsafe { render_apple_emoji(s.as_ptr(), buffer.make_mut_bytes().as_mut_ptr(), 36) } {
        Some(Image::from_rgba8_premultiplied(buffer))
    } else {
        None
    }
}
#[cfg(not(target_os = "macos"))]
fn emoji(_: &str) -> Option<Image> {
    None
}

pub fn runs(title: &str) -> ModelRc<Run> {
    let mut runs = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, runs: &mut Vec<Run>| {
        if !text.is_empty() {
            runs.push(Run {
                label: std::mem::take(text).into(),
                ..Default::default()
            })
        }
    };
    for g in title.graphemes(true).take(160) {
        if g.contains('\u{fe0f}')
            || g.chars()
                .any(|c| matches!(c,'\u{2600}'..='\u{27bf}'|'\u{1f000}'..='\u{1faff}'))
        {
            if let Some(icon) = emoji(g) {
                flush(&mut text, &mut runs);
                runs.push(Run {
                    icon,
                    ..Default::default()
                });
                continue;
            }
        }
        text.push_str(g);
    }
    flush(&mut text, &mut runs);
    runs.as_slice().into()
}
