//! Turns the pages of a PDF into pictures, without any outside program.

use anyhow::{Result, anyhow, ensure};
use hayro::{
    PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings,
    hayro_syntax::Pdf, render, vello_cpu::color::palette::css::WHITE,
};
use std::path::{Path, PathBuf};

/// Pixels across; enough for a full HD projector.
const WIDTH: f32 = 1920.0;

/// Writes one picture per page into `dir` and returns them in order.
pub fn pages(file: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let pdf = Pdf::new(std::fs::read(file)?)
        .map_err(|_| anyhow!("{} is damaged or protected", file.display()))?;
    let (cache, settings) = (RenderCache::new(), InterpreterSettings::default());
    let mut pictures = Vec::new();
    for (index, page) in pdf.pages().iter().enumerate() {
        let (width, height) = page.render_dimensions();
        ensure!(width >= 1.0 && height >= 1.0, "page {} has no size", index + 1);
        // Tall pages are limited by their height instead.
        let scale = (WIDTH / width).min(2.0 * WIDTH / height);
        let look = PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE };
        let picture = render(page, &cache, &settings, &RenderSettings::default(), &look);
        let png = picture.into_png().map_err(|error| anyhow!("page {}: {error}", index + 1))?;
        let path = dir.join(format!("slide-{:04}.png", index + 1));
        std::fs::write(&path, png)?;
        pictures.push(path);
    }
    ensure!(!pictures.is_empty(), "this file has no slides");
    Ok(pictures)
}
