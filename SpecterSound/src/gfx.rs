//! Dibujo con Direct2D por software: no carga el controlador de la GPU, que ocupa mucha memoria.
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

pub type Color = D2D1_COLOR_F;
pub const fn rgb(v: u32) -> Color {
    rgba(v, 1.0)
}
pub const fn rgba(v: u32, a: f32) -> Color {
    Color { r: (v >> 16 & 255) as f32 / 255.0, g: (v >> 8 & 255) as f32 / 255.0, b: (v & 255) as f32 / 255.0, a }
}
pub fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x0, top: y0, right: x1, bottom: y1 }
}

pub struct Theme {
    pub bg: Color,
    pub text: Color,
    pub dim: Color,
    pub line: Color,
    pub hover: Color,
    pub track: Color,
    pub fill: Color,
    pub peak: Color,
    pub thumb: Color,
    pub muted: Color,
    pub border: u32,
}

impl Theme {
    pub fn new(light: bool) -> Self {
        if light {
            Theme {
                bg: rgb(0xF6F4FC),
                text: rgb(0x1D1930),
                dim: rgb(0x625C78),
                line: rgb(0xE0DBEE),
                hover: rgb(0xE9E4F7),
                track: rgb(0xCFC8E2),
                fill: rgb(0xA594F5),
                peak: rgb(0x5B3FD6),
                thumb: rgb(0x5B3FD6),
                muted: rgb(0xA29DB3),
                border: 0xDCD6EC,
            }
        } else {
            Theme {
                bg: rgb(0x1D1A29),
                text: rgb(0xF3F0FF),
                dim: rgb(0xA8A1C0),
                line: rgb(0x322D45),
                hover: rgb(0x2B263C),
                track: rgb(0x443D5E),
                fill: rgb(0x6F55DC),
                peak: rgb(0x5EEAD4),
                thumb: rgb(0xB3A4FF),
                muted: rgb(0x6D6785),
                border: 0x3A3450,
            }
        }
    }
}

/// Imagen en memoria sobre la que se dibuja antes de copiarla a la ventana.
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bmp.into());
            Ok(Surface { dc, bmp, old, bits: bits as _, w, h })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    fn into_icon(mut self) -> Result<HICON> {
        // Los iconos usan alfa sin premultiplicar.
        for p in self.pixels().chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a > 0 {
                for c in &mut p[..3] {
                    *c = (*c as u32 * 255 / a).min(255) as u8;
                }
            }
        }
        unsafe {
            let mask = CreateBitmap(self.w, self.h, 1, 1, None);
            SelectObject(self.dc, self.old);
            let icon =
                CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: self.bmp, ..Default::default() });
            let _ = DeleteObject(mask.into());
            icon
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Font {
    Title,
    Body,
    Number,
    Glyph,
}

pub struct Gfx {
    factory: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    fonts: [IDWriteTextFormat; 4],
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&rgb(0), None)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    miterLimit: 1.0,
                    ..Default::default()
                },
                None,
            )?;
            let font = |family: PCWSTR, weight, size: f32, align| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("es-ES"),
                )?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let dots = dw.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(
                    &DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() },
                    &dots,
                )?;
                Ok(f)
            };
            let ui = w!("Segoe UI");
            let fonts = [
                font(ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 14.0, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                font(ui, DWRITE_FONT_WEIGHT_NORMAL, 13.0, DWRITE_TEXT_ALIGNMENT_LEADING)?,
                font(ui, DWRITE_FONT_WEIGHT_NORMAL, 13.0, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
                font(w!("Segoe Fluent Icons"), DWRITE_FONT_WEIGHT_NORMAL, 16.0, DWRITE_TEXT_ALIGNMENT_CENTER)?,
            ];
            Ok(Gfx { factory, rt, brush, round, fonts })
        }
    }

    pub fn draw(&self, s: &Surface, scale: f32, bg: Color, f: impl FnOnce(&Self)) -> Result<()> {
        unsafe {
            self.rt.BindDC(s.dc, &RECT { left: 0, top: 0, right: s.w, bottom: s.h })?;
            self.rt.SetDpi(96.0 * scale, 96.0 * scale);
            self.rt.BeginDraw();
            self.rt.Clear(Some(&bg));
            f(self);
            self.rt.EndDraw(None, None)
        }
    }

    fn ink(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, c: Color) {
        unsafe {
            self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, self.ink(c));
        }
    }

    pub fn frame(&self, r: D2D_RECT_F, radius: f32, c: Color) {
        unsafe {
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius },
                self.ink(c),
                1.5,
                None,
            );
        }
    }

    pub fn circle(&self, x: f32, y: f32, r: f32, c: Color) {
        unsafe {
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: r, radiusY: r }, self.ink(c));
        }
    }

    pub fn text(&self, s: &str, font: Font, r: D2D_RECT_F, c: Color) {
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.rt.DrawText(
                &s,
                &self.fonts[font as usize],
                &r,
                self.ink(c),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn image(&self, b: &ID2D1Bitmap, r: D2D_RECT_F, opacity: f32) {
        unsafe { self.rt.DrawBitmap(b, Some(&r), opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) }
    }

    /// Icono de un ejecutable, al tamaño exacto en píxeles.
    pub fn exe_icon(&self, path: &str, px: i32) -> Option<ID2D1Bitmap> {
        unsafe {
            let path = crate::util::wide(path);
            let mut icon = HICON::default();
            SHDefExtractIconW(PCWSTR(path.as_ptr()), 0, 0, Some(&mut icon), None, px as u32).ok().ok()?;
            if icon.is_invalid() {
                return None;
            }
            let b = self.icon_bitmap(icon, px);
            let _ = DestroyIcon(icon);
            b.ok()
        }
    }

    unsafe fn icon_bitmap(&self, icon: HICON, px: i32) -> Result<ID2D1Bitmap> {
        unsafe {
            let mut s = Surface::new(px, px)?;
            DrawIconEx(s.dc, 0, 0, icon, px, px, 0, None, DI_NORMAL)?;
            // Los iconos antiguos no tienen alfa: se reconstruye a partir de su máscara.
            if s.pixels().chunks_exact(4).all(|p| p[3] == 0) {
                let mut m = Surface::new(px, px)?;
                DrawIconEx(m.dc, 0, 0, icon, px, px, 0, None, DI_MASK)?;
                for (p, m) in s.pixels().chunks_exact_mut(4).zip(m.pixels().chunks_exact(4)) {
                    if m[0] == 0 { p[3] = 255 } else { p.fill(0) }
                }
            }
            self.rt.CreateBitmap(
                D2D_SIZE_U { width: px as u32, height: px as u32 },
                Some(s.pixels().as_ptr() as _),
                px as u32 * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )
        }
    }

    /// El fantasma: `waves` de 0 a 3 según el volumen, o una equis si está en silencio.
    pub fn ghost(&self, x: f32, y: f32, size: f32, c: Color, waves: u32, muted: bool) -> Result<()> {
        let k = size / 32.0;
        let p = |a: f32, b: f32| Vector2 { x: x + a * k, y: y + b * k };
        let arc = |to: Vector2, rx: f32, ry: f32| D2D1_ARC_SEGMENT {
            point: to,
            size: D2D_SIZE_F { width: rx * k, height: ry * k },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        unsafe {
            let body = self.factory.CreatePathGeometry()?;
            let s = body.Open()?;
            s.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
            s.BeginFigure(p(1.0, 13.0), D2D1_FIGURE_BEGIN_FILLED);
            s.AddArc(&arc(p(19.0, 13.0), 9.0, 9.0));
            s.AddLine(p(19.0, 27.0));
            // El borde inferior es una onda.
            for (cx, cy, ex) in [(17.5, 31.0, 16.0), (14.5, 23.0, 13.0), (11.5, 31.0, 10.0), (8.5, 23.0, 7.0), (5.5, 31.0, 4.0), (2.5, 23.0, 1.0)] {
                s.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: p(cx, cy), point2: p(ex, 27.0) });
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            for ex in [7.0, 13.2] {
                s.BeginFigure(p(ex - 1.8, 13.5), D2D1_FIGURE_BEGIN_FILLED);
                s.AddArc(&arc(p(ex + 1.8, 13.5), 1.8, 2.7));
                s.AddArc(&arc(p(ex - 1.8, 13.5), 1.8, 2.7));
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            s.Close()?;
            self.rt.FillGeometry(&body, self.ink(c), None);

            let lines = self.factory.CreatePathGeometry()?;
            let s = lines.Open()?;
            if muted {
                for (a, b) in [(p(23.0, 12.5), p(30.0, 19.5)), (p(30.0, 12.5), p(23.0, 19.5))] {
                    s.BeginFigure(a, D2D1_FIGURE_BEGIN_HOLLOW);
                    s.AddLine(b);
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                }
            } else {
                for i in 0..waves.min(3) {
                    let (wx, h) = (22.3 + i as f32 * 3.6, 2.6 + i as f32 * 2.9);
                    s.BeginFigure(p(wx, 16.0 - h), D2D1_FIGURE_BEGIN_HOLLOW);
                    s.AddArc(&arc(p(wx, 16.0 + h), h * 1.35, h * 1.35));
                    s.EndFigure(D2D1_FIGURE_END_OPEN);
                }
            }
            s.Close()?;
            self.rt.DrawGeometry(&lines, self.ink(c), 2.1 * k, &self.round);
        }
        Ok(())
    }

    pub fn tray_icon(&self, px: i32, light: bool, waves: u32, muted: bool) -> Result<HICON> {
        let s = Surface::new(px, px)?;
        let c = if light { rgb(0x1D1930) } else { rgb(0xFFFFFF) };
        self.draw(&s, 1.0, rgba(0, 0.0), |g| {
            let _ = g.ghost(0.0, 0.0, px as f32, c, waves, muted);
        })?;
        s.into_icon()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dibuja el icono de la bandeja en sus tamaños reales. Con SPECTER_SHEET guarda la lámina.
    #[test]
    fn tray_icons() {
        let g = Gfx::new().unwrap();
        let states = [(0, false), (1, false), (2, false), (3, false), (0, true)];
        let mut s = Surface::new(200, 120).unwrap();
        g.draw(&s, 1.0, rgb(0x202020), |g| {
            for (row, px) in [16, 20, 24, 32].into_iter().enumerate() {
                for (i, (waves, muted)) in states.into_iter().enumerate() {
                    g.ghost(4.0 + 38.0 * i as f32, 4.0 + 27.0 * row as f32, px as f32, rgb(0xFFFFFF), waves, muted).unwrap();
                }
            }
        })
        .unwrap();
        assert!(s.pixels().chunks_exact(4).any(|p| p[0] > 200));
        for (waves, muted) in states {
            let icon = g.tray_icon(16, false, waves, muted).unwrap();
            assert!(!icon.is_invalid());
            unsafe { DestroyIcon(icon).unwrap() };
        }
        if let Some(path) = std::env::var_os("SPECTER_SHEET") {
            let mut f = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
            f.extend(s.w.to_le_bytes());
            f.extend((-s.h).to_le_bytes());
            f.extend(b"\x01\0\x20\0");
            f.extend([0; 24]);
            f.extend(s.pixels().iter());
            std::fs::write(path, f).unwrap();
        }
    }
}
