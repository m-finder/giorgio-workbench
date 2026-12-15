use super::Span;
use cpui::{Bitmap, Ui};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

#[derive(Default)]
pub(super) struct Cache {
    targets: BTreeMap<String, (Instant, Option<PathBuf>)>,
    images: BTreeMap<PathBuf, (Option<(SystemTime, u64)>, Result<Bitmap, String>)>,
}

impl Cache {
    pub(super) fn show(&mut self, ui: &mut Ui<'_>, location: (&Path, &Path), span: &Span) {
        let Some(target) = span.link.as_deref() else {
            return;
        };
        let resolved = self.targets.entry(target.into()).or_insert_with(|| {
            (
                Instant::now(),
                crate::images::resolve(location.0, location.1, target),
            )
        });
        if resolved.0.elapsed() >= crate::WORKSPACE_POLL_INTERVAL
            && !resolved.1.as_ref().is_some_and(|path| path.is_file())
        {
            *resolved = (
                Instant::now(),
                crate::images::resolve(location.0, location.1, target),
            );
        }
        let Some(path) = &resolved.1 else {
            ui.text(format!("找不到图片：{target}")).muted();
            return;
        };
        let stamp = fs::metadata(path)
            .ok()
            .and_then(|metadata| metadata.modified().ok().map(|time| (time, metadata.len())));
        let image = self
            .images
            .entry(path.clone())
            .or_insert_with(|| (stamp, crate::images::load(path)));
        if image.0 != stamp {
            *image = (stamp, crate::images::load(path));
        }
        match &image.1 {
            Ok(image) => {
                let (width, height) = image.size();
                ui.row().w_fill().overflow_hidden().children(|ui| {
                    let scale = (ui.available_width() / width as f32).min(1.0);
                    ui.image(image)
                        .size(width as f32 * scale, height as f32 * scale)
                        .alt(if span.text.is_empty() {
                            target
                        } else {
                            &span.text
                        });
                });
            }
            Err(error) => {
                ui.text(format!("图片无法预览：{error}")).muted();
            }
        }
    }
}
