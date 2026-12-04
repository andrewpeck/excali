//! Rasterizes / converts the generated SVG into PNG and PDF.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use resvg::{tiny_skia, usvg};
use usvg::fontdb;

pub fn parse_svg(svg: &str, db: Arc<fontdb::Database>) -> Result<usvg::Tree> {
    let options = usvg::Options {
        fontdb: db,
        ..Default::default()
    };
    usvg::Tree::from_str(svg, &options).context("failed to parse generated SVG")
}

/// Rasterizes at the SVG's own width/height, which already include any
/// scaling (see `svg::RenderOptions::scale`).
pub fn png(tree: &usvg::Tree) -> Result<Vec<u8>> {
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| anyhow!("cannot allocate {}x{} image", size.width(), size.height()))?;
    resvg::render(tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap.encode_png().context("failed to encode PNG")
}

pub fn pdf(tree: &usvg::Tree) -> Result<Vec<u8>> {
    svg2pdf::to_pdf(
        tree,
        svg2pdf::ConversionOptions::default(),
        svg2pdf::PageOptions::default(),
    )
    .map_err(|e| anyhow!("PDF conversion failed: {e}"))
}
