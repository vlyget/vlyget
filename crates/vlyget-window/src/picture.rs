//! Pictures from packages, as bitmaps that GDI can draw.

use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

/// A picture at the size it's drawn at.
pub struct Picture {
    bitmap: HBITMAP,
    width: i32,
    height: i32,
}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.bitmap.into()) };
    }
}

impl Picture {
    /// Made `width` wide. Its height follows from that.
    pub fn new(png: &[u8], width: i32) -> Result<Self> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(png)?;
            let decoder = factory.CreateDecoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
            let frame = decoder.GetFrame(0)?;
            let (mut real_width, mut real_height) = (0, 0);
            frame.GetSize(&mut real_width, &mut real_height)?;
            let height =
                (i64::from(width) * i64::from(real_height) / i64::from(real_width.max(1))).clamp(1, 4096) as i32;

            let converter = factory.CreateFormatConverter()?;
            let format = &GUID_WICPixelFormat32bppPBGRA;
            converter.Initialize(&frame, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&converter, width as u32, height as u32, WICBitmapInterpolationModeFant)?;

            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // from top to bottom
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let picture = Self { bitmap, width, height };
            let stride = width as usize * 4;
            let bits = std::slice::from_raw_parts_mut(bits.cast::<u8>(), stride * height as usize);
            scaler.cast::<IWICBitmapSource>()?.CopyPixels(std::ptr::null(), stride as u32, bits)?;
            Ok(picture)
        }
    }

    /// At most `height` of it, from its middle.
    pub fn shown_height(&self, most: i32) -> i32 {
        self.height.min(most)
    }

    pub fn draw(&self, to: HDC, x: i32, y: i32, height: i32) {
        unsafe {
            let from = CreateCompatibleDC(Some(to));
            let old = SelectObject(from, self.bitmap.into());
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
                ..Default::default()
            };
            let top = (self.height - height) / 2;
            let _ = AlphaBlend(to, x, y, self.width, height, from, 0, top, self.width, height, blend);
            SelectObject(from, old);
            let _ = DeleteDC(from);
        }
    }
}
