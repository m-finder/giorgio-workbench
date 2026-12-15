use super::{render, Preview};
use cpui::{Context, Offscreen, Theme, Ui};
use std::{
    io,
    path::{Path, PathBuf},
};

const WIDTH: f32 = 800.0;
const SCALE: f32 = 2.0;
const MAX_HEIGHT: f32 = 8192.0 / SCALE;

struct Export {
    source: String,
    preview: Preview,
    location: (PathBuf, PathBuf),
    height: f32,
}

impl cpui::App for Export {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, content) = ui
            .column()
            .w_fill()
            .p(32)
            .bg_surface()
            .children_with_response(|ui| {
                render(
                    ui,
                    &mut self.source,
                    &mut self.preview,
                    0,
                    false,
                    None,
                    (&self.location.0, &self.location.1),
                );
            });
        self.height = content.rect().h.ceil().max(64.0);
    }
}

pub(crate) fn export_png(
    path: &Path,
    source: &str,
    theme: Theme,
    location: (&Path, &Path),
) -> io::Result<()> {
    let mut document = Export {
        source: source.into(),
        preview: Preview {
            exporting: true,
            ..Preview::default()
        },
        location: (location.0.to_owned(), location.1.to_owned()),
        height: 0.0,
    };
    let mut context = Context::new(theme);
    let mut target =
        Offscreen::new(WIDTH, 64.0, SCALE).map_err(|error| io::Error::other(error.to_string()))?;
    context.frame(&mut target, &mut document);
    context.frame(&mut target, &mut document);
    if document.height > MAX_HEIGHT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "内容过长，PNG 高度超过 8192 像素导出限制",
        ));
    }
    let mut target = Offscreen::new(WIDTH, document.height, SCALE)
        .map_err(|error| io::Error::other(error.to_string()))?;
    context.frame(&mut target, &mut document);
    let snapshot = target.snapshot();
    image::save_buffer_with_format(
        path,
        &snapshot
            .pixels
            .iter()
            .flat_map(|pixel| {
                [
                    (pixel >> 16) as u8,
                    (pixel >> 8) as u8,
                    *pixel as u8,
                    (pixel >> 24) as u8,
                ]
            })
            .collect::<Vec<_>>(),
        snapshot.width,
        snapshot.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_documents_export_with_the_preview_background() {
        let root = crate::tests::TestWorkspace::new();
        for dark in [false, true] {
            let path = root.0.join(if dark { "empty.jpg" } else { "empty" });
            let theme = crate::theme(dark);
            export_png(&path, "", theme, (&root.0, Path::new("note.md"))).unwrap();
            let image = image::load_from_memory_with_format(
                &std::fs::read(path).unwrap(),
                image::ImageFormat::Png,
            )
            .unwrap()
            .to_rgba8();
            assert!(
                image.dimensions() == (1600, 128)
                    && image.pixels().all(|pixel| {
                        pixel.0
                            == [
                                (theme.surface.r * 255.0).round() as u8,
                                (theme.surface.g * 255.0).round() as u8,
                                (theme.surface.b * 255.0).round() as u8,
                                255,
                            ]
                    }),
            );
        }
    }

    #[test]
    fn oversized_documents_are_rejected_without_creating_a_file() {
        let root = crate::tests::TestWorkspace::new();
        let path = root.0.join("oversized.png");
        let error = export_png(
            &path,
            &"正文\n\n".repeat(300),
            crate::theme(false),
            (&root.0, Path::new("note.md")),
        )
        .unwrap_err();
        assert!(error.kind() == io::ErrorKind::InvalidInput && !path.exists());
    }
}
