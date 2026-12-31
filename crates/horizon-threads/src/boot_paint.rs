//! The game window's boot screen before wgpu's first frame: the renderer's
//! device and pipelines take seconds to build, and winit's window sits white
//! until a frame is presented. The game draws its boot animation
//! (`ui_theme::BootPainter`) on the CPU meanwhile and shows it with GDI here.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DT_CALCRECT, DT_CENTER,
    DT_LEFT, DT_NOCLIP, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW,
    FF_DONTCARE, FillRect, GetDC, GetStockObject, NULL_PEN, OUT_DEFAULT_PRECIS, ReleaseDC,
    RoundRect, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};

/// The wordmark on the pure black.
const WORDMARK: COLORREF = 0x00ff_ffff;
/// The console's lines, `0x9BA1A6` in GDI's `0x00bbggrr`.
const CONSOLE: COLORREF = 0x00a6_a19b;
/// Clean boot palette in GDI's `0x00bbggrr` (matches `ui_theme::draw_clean_boot`).
const CLEAN_BG: COLORREF = 0x0012_0b0b;
const CLEAN_TEXT: COLORREF = 0x00f8_f4f3;
const CLEAN_TRACK: COLORREF = 0x0038_2828;
const CLEAN_PILL: COLORREF = 0x00ff_575a;

/// GDI's font table is global to the process: the bundled faces register once
/// across every paint.
static FACES: Once = Once::new();
static CLEAN_FACE: Once = Once::new();

fn register_font(font: &'static [u8]) {
    let mut count = 0u32;
    // SAFETY: `font` is a `'static` slice valid for the process lifetime, and
    // `pNumFonts` (`&raw mut count`) points to writable `u32` storage.
    unsafe {
        AddFontMemResourceEx(
            font.as_ptr().cast(),
            font.len() as u32,
            std::ptr::null(),
            (&raw mut count).cast_const(),
        );
    }
}

fn create_face(px: i32, weight: i32, name: &str) -> windows_sys::Win32::Graphics::Gdi::HFONT {
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `name` is null-terminated UTF-16 living for the duration of the call.
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            FF_DONTCARE as u32,
            name.as_ptr(),
        )
    }
}

/// Paints the minimal dark boot screen on `hwnd` before wgpu's first frame:
/// centered `title` and an animated sliding progress pill, with no tagline and
/// no console log lines. Matches `ui_theme::draw_clean_boot`.
pub fn paint_clean(hwnd: isize, semibold: &'static [u8], title: &str, elapsed: f32) {
    let hwnd = hwnd as HWND;
    CLEAN_FACE.call_once(|| register_font(semibold));
    // SAFETY: `hwnd` is a valid window handle owned by the caller on Windows; all GDI
    // objects created below are selected out and deleted before releasing `window_dc`.
    unsafe {
        let window_dc = GetDC(hwnd);
        if window_dc.is_null() {
            return;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rect);
        if rect.right <= rect.left || rect.bottom <= rect.top {
            let _ = ReleaseDC(hwnd, window_dc);
            return;
        }
        let mem = CreateCompatibleDC(window_dc);
        let bitmap = CreateCompatibleBitmap(window_dc, rect.right, rect.bottom);
        if mem.is_null() || bitmap.is_null() {
            if !bitmap.is_null() {
                let _ = DeleteObject(bitmap);
            }
            if !mem.is_null() {
                let _ = DeleteDC(mem);
            }
            let _ = ReleaseDC(hwnd, window_dc);
            return;
        }
        let old_bitmap = SelectObject(mem, bitmap);
        let hdc = mem;
        let (w, h) = (
            (rect.right - rect.left) as f32,
            (rect.bottom - rect.top) as f32,
        );
        let bg = CreateSolidBrush(CLEAN_BG);
        FillRect(hdc, &rect, bg);
        let _ = DeleteObject(bg);

        let density = (w / 1040.0).min(h / 700.0).clamp(1.0, 4.0);
        let (ui_w, ui_h) = (w / density, h / density);
        let size_dp = (ui_w / 20.0).clamp(40.0, 64.0);
        let line_h_dp = (size_dp * 1.45).round();
        let bar_w_dp = (ui_w * 0.18).clamp(160.0, 260.0);
        let bar_h_dp = 4.0;
        let gap_dp = (size_dp * 0.45).clamp(16.0, 28.0);
        let block_dp = line_h_dp + gap_dp + bar_h_dp;
        let top_dp = (ui_h - block_dp) / 2.0;

        let mark = create_face((size_dp * density).round() as i32, 600, "Geist SemiBold");
        let old_mark = SelectObject(hdc, mark);
        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, CLEAN_TEXT);
        let text: Vec<u16> = title.encode_utf16().collect();
        let mut mark_rect = RECT {
            left: 0,
            top: (top_dp * density).round() as i32,
            right: w as i32,
            bottom: ((top_dp + line_h_dp) * density).round() as i32,
        };
        DrawTextW(
            hdc,
            text.as_ptr(),
            text.len() as i32,
            &mut mark_rect,
            DT_CENTER | DT_SINGLELINE | DT_NOCLIP | DT_VCENTER,
        );
        SelectObject(hdc, old_mark);
        let _ = DeleteObject(mark);

        let bar_x = (((ui_w - bar_w_dp) / 2.0) * density).round() as i32;
        let bar_y = ((top_dp + line_h_dp + gap_dp) * density).round() as i32;
        let bar_w = (bar_w_dp * density).round() as i32;
        let bar_h = (bar_h_dp * density).round().max(1.0) as i32;
        let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
        let track = CreateSolidBrush(CLEAN_TRACK);
        let old_brush = SelectObject(hdc, track);
        RoundRect(
            hdc,
            bar_x,
            bar_y,
            bar_x + bar_w + 1,
            bar_y + bar_h + 1,
            bar_h,
            bar_h,
        );

        let pill_w_dp = bar_w_dp * 0.25;
        let turn = (elapsed * 2.4).sin() * 0.5 + 0.5;
        let pill_x =
            (((ui_w - bar_w_dp) / 2.0 + (bar_w_dp - pill_w_dp) * turn) * density).round() as i32;
        let pill_w = (pill_w_dp * density).round().max(1.0) as i32;
        let pill = CreateSolidBrush(CLEAN_PILL);
        SelectObject(hdc, pill);
        RoundRect(
            hdc,
            pill_x,
            bar_y,
            pill_x + pill_w + 1,
            bar_y + bar_h + 1,
            bar_h,
            bar_h,
        );

        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        let _ = DeleteObject(track);
        let _ = DeleteObject(pill);

        BitBlt(
            window_dc,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            hdc,
            rect.left,
            rect.top,
            SRCCOPY,
        );
        SelectObject(hdc, old_bitmap);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(hdc);
        let _ = ReleaseDC(hwnd, window_dc);
    }
}

/// Paints the client area of the window at `hwnd` black, the wordmark centred
/// and the console's last lines at the bottom left — the same look as the
/// game's `ui_theme::draw_boot`, which takes over when the renderer presents
/// its first frame.
///
/// `semibold` and `mono` are the faces' TTF bytes (`Geist SemiBold`,
/// `Geist Mono`), which must outlive the process: `AddFontMemResourceEx`
/// keeps referencing them. Repainting is safe and cheap (a background thread
/// may call this as the console's lines arrive).
pub fn paint(hwnd: isize, semibold: &'static [u8], mono: &'static [u8], logs: &[String]) {
    let hwnd = hwnd as HWND;
    // SAFETY: an all-zero `BITMAPINFO` is a valid value of this plain C struct.
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        // Negative: the first row is the top one.
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..info.bmiHeader
    };
    // SAFETY: `hwnd` is a valid window handle owned by the caller; `pixels` holds the
    // `width * height` 32-bit texels `info` describes (checked above), and the DC is
    // released before returning.
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        SetDIBitsToDevice(
            dc,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            height,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        );
        let _ = ReleaseDC(hwnd, dc);
    }
}
