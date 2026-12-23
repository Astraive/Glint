//! What a surface's window shows itself: a plain ground until its page is there,
//! and Glint's mark (SEC-003).

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
    DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE,
    DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FillRect, HDC, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::core::w;

use super::appbar::to_win;
use crate::displays::{Display, Mark, Rect};

/// Glint's own colors, whatever the theme's are, so that the mark looks the same
/// everywhere.
const MARK_GROUND: (u8, u8, u8) = (0x14, 0x15, 0x18);
const MARK_TEXT: (u8, u8, u8) = (0xc8, 0xcc, 0xd2);

pub(super) fn color((red, green, blue): (u8, u8, u8)) -> COLORREF {
    COLORREF(u32::from(red) | u32::from(green) << 8 | u32::from(blue) << 16)
}

/// Paints everything the page does not cover.
pub(super) fn paint(
    window: HWND,
    ground: (u8, u8, u8),
    mark: Mark,
    theme: &str,
    display: &Display,
    size: (i32, i32),
) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: called for WM_PAINT of this thread's window and ended below.
    let canvas = unsafe { BeginPaint(window, &mut paint) };
    let (page, field) = mark.split(display, size.0, size.1);
    fill(canvas, page, ground);
    if let Some(field) = field {
        fill(canvas, field, MARK_GROUND);
        // SAFETY: only changes how this canvas draws text.
        unsafe {
            SetBkMode(canvas, TRANSPARENT);
            SetTextColor(canvas, color(MARK_TEXT));
        }
        if mark == Mark::End && field.height() >= display.pixels(28) {
            let middle = field.top + field.height() / 2;
            let upper = Rect {
                bottom: middle,
                ..field
            };
            let lower = Rect {
                top: middle,
                ..field
            };
            text(canvas, "Glint", upper, display.pixels(12));
            text(canvas, theme, lower, display.pixels(11));
        } else {
            text(
                canvas,
                &format!("Glint \u{b7} {theme}"),
                field,
                display.pixels(12),
            );
        }
    }
    // SAFETY: begun above.
    let _ = unsafe { EndPaint(window, &paint) };
}

fn fill(canvas: HDC, area: Rect, with: (u8, u8, u8)) {
    // SAFETY: a brush of our own, deleted after its only use.
    unsafe {
        let brush = CreateSolidBrush(color(with));
        FillRect(canvas, &to_win(area), brush);
        let _ = DeleteObject(brush.into());
    }
}

fn text(canvas: HDC, text: &str, area: Rect, height: i32) {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    let mut area: RECT = to_win(area);
    let format: DRAW_TEXT_FORMAT =
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX;
    // SAFETY: the font is ours, leaves the canvas before it is deleted, and the
    // text brings its length.
    unsafe {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let before = SelectObject(canvas, font.into());
        DrawTextW(canvas, &mut units, &mut area, format);
        SelectObject(canvas, before);
        let _ = DeleteObject(font.into());
    }
}
