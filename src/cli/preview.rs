//! Mask previews drawn with the editor's object renderer.
//!
//! The mask is rasterized off screen with the same rendering the designer
//! canvas uses, so text, fonts, pictures, colours, fill and line attributes
//! appear as in the editor, and hidden containers are left out. Optionally,
//! object bounds from the canvas layout are drawn on top.
use super::snapshot::active_mask;
use super::AiDesignState;
use ag_iso_stack::object_pool::{object::Object, ObjectId};
use image::{imageops::FilterType, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

pub const MAX_AI_PREVIEW_WIDTH: u32 = 800;
pub const MAX_AI_PREVIEW_HEIGHT: u32 = 600;
/// Largest mask rasterized at its native size; larger masks are refused.
const MAX_RENDER_PIXELS: usize = 4096 * 4096;
#[derive(Debug, Clone)]
pub struct AiImage {
    pub mime_type: String,
    pub bytes: Vec<u8>,
}
#[derive(Debug, Clone)]
pub struct RenderedPreview {
    pub width: u32,
    pub height: u32,
    pub image: AiImage,
    pub mask_id: u16,
    /// Mask pixels per preview pixel side (1.0 when not downscaled).
    pub scale: f32,
}
#[derive(Debug, Clone)]
pub enum PreviewError {
    NoActiveMask,
    MissingMask,
    NotAMask(u16),
    Render(String),
    Encode(String),
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoActiveMask => write!(f, "The Working Set has no active mask; pass --mask"),
            Self::MissingMask => write!(f, "The requested mask does not exist"),
            Self::NotAMask(id) => write!(
                f,
                "Object {id} is not a Data Mask or Alarm Mask; preview renders masks"
            ),
            Self::Render(message) => write!(f, "Rendering failed: {message}"),
            Self::Encode(message) => write!(f, "PNG encoding failed: {message}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PreviewOptions {
    /// Object bounds (in mask pixels) to draw on top of the rendering.
    pub outlines: Vec<eframe::egui::Rect>,
}

/// Fit a square mask into the preview bounds without upscaling.
fn dimensions(size: u16) -> (u32, u32) {
    let side = u32::from(size.max(1))
        .min(MAX_AI_PREVIEW_WIDTH)
        .min(MAX_AI_PREVIEW_HEIGHT);
    (side, side)
}

/// Render a mask of an explicitly selected design state to a bounded PNG.
/// When `mask_id` is omitted, the state's active mask is used.
pub fn render_design_preview(
    state: &AiDesignState,
    mask_id: Option<u16>,
) -> Result<RenderedPreview, PreviewError> {
    render_design_preview_with(state, mask_id, PreviewOptions::default())
}

pub fn render_design_preview_with(
    state: &AiDesignState,
    requested_mask: Option<u16>,
    options: PreviewOptions,
) -> Result<RenderedPreview, PreviewError> {
    let pool = &state.pool;
    let mask = match requested_mask {
        Some(id) => ObjectId::new(id).map_err(|_| PreviewError::MissingMask)?,
        None => active_mask(pool).ok_or(PreviewError::NoActiveMask)?,
    };
    let object = pool.object_by_id(mask).ok_or(PreviewError::MissingMask)?;
    if !matches!(object, Object::DataMask(_) | Object::AlarmMask(_)) {
        return Err(PreviewError::NotAMask(mask.value()));
    }
    let size = state.mask_size.max(1);
    let raster = crate::graphics_context_raster::rasterize(
        pool,
        object,
        size,
        size,
        state.vt_version,
        state.soft_key_size,
        MAX_RENDER_PIXELS,
    )
    .map_err(PreviewError::Render)?;
    let mut pixels = RgbaImage::from_fn(u32::from(size), u32::from(size), |x, y| {
        let pixel = raster.pixels[y as usize * usize::from(size) + x as usize];
        // The mask background is opaque; flatten any uncovered pixel on white.
        let [r, g, b, a] = pixel.to_array();
        let inverse = 255 - u16::from(a);
        let over = |c: u8| (u16::from(c) + inverse).min(255) as u8;
        Rgba([over(r), over(g), over(b), 255])
    });
    draw_outlines(&mut pixels, &options.outlines);
    let (width, height) = dimensions(size);
    if width != u32::from(size) {
        pixels = image::imageops::resize(&pixels, width, height, FilterType::Triangle);
    }
    let mut bytes = Vec::new();
    pixels
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|e| PreviewError::Encode(e.to_string()))?;
    Ok(RenderedPreview {
        width,
        height,
        image: AiImage {
            mime_type: "image/png".into(),
            bytes,
        },
        mask_id: mask.value(),
        scale: f32::from(size) / width as f32,
    })
}

fn draw_outlines(pixels: &mut RgbaImage, outlines: &[eframe::egui::Rect]) {
    let (width, height) = pixels.dimensions();
    let colour = Rgba([255, 0, 255, 255]);
    for rect in outlines {
        if rect.width() < 1.0 || rect.height() < 1.0 {
            continue;
        }
        let x0 = rect.min.x.round() as i64;
        let y0 = rect.min.y.round() as i64;
        let x1 = rect.max.x.round() as i64 - 1;
        let y1 = rect.max.y.round() as i64 - 1;
        let mut put = |x: i64, y: i64| {
            if (0..i64::from(width)).contains(&x) && (0..i64::from(height)).contains(&y) {
                pixels.put_pixel(x as u32, y as u32, colour);
            }
        };
        for x in x0.max(0)..=x1.min(i64::from(width)) {
            put(x, y0);
            put(x, y1);
        }
        for y in y0.max(0)..=y1.min(i64::from(height)) {
            put(x0, y);
            put(x1, y);
        }
    }
}
