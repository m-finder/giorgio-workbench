use cpui::{raw_window_handle::HasWindowHandle, Options, Rect, Ui};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct WindowState {
    size: Option<(f32, f32)>,
    position: Option<(f32, f32)>,
    maximized: bool,
    fullscreen: bool,
    #[serde(skip)]
    first_frame: Option<Duration>,
}

impl WindowState {
    pub(crate) fn options(&self, mut options: Options) -> Options {
        let (min_w, min_h) = options.min_size.unwrap_or((1.0, 1.0));
        if let Some((w, h)) = self.size {
            if w.is_finite() && h.is_finite() && w >= min_w && h >= min_h {
                options = options.size(w, h);
            }
        }
        if let Some((x, y)) = self.position {
            if x.is_finite() && y.is_finite() {
                options = options.position(x, y);
            }
        }
        options
    }

    pub(crate) fn update(&mut self, ui: &mut Ui<'_>) -> bool {
        if ui.window_handle().is_err() || self.first_frame == Some(ui.elapsed()) {
            return false;
        }
        let mut position = ui.window_position();
        let (w, h) = ui.window_size();
        let size = (w * ui.zoom(), h * ui.zoom());
        if self.first_frame.is_none() {
            self.first_frame = Some(ui.elapsed());
            if let Some((x, y)) = position.filter(|_| self.position.is_some()) {
                const TITLE_HEIGHT: f32 = 44.0;
                let title = Rect::new(x, y, size.0, TITLE_HEIGHT);
                let screens = ui.monitors();
                let visible = screens.iter().any(|screen| {
                    let overlap = title.intersect(screen.work_area);
                    overlap.w >= TITLE_HEIGHT && overlap.h >= TITLE_HEIGHT / 2.0
                });
                if !visible && !screens.is_empty() {
                    let screen = screens.iter().find(|s| s.primary).unwrap_or(&screens[0]);
                    let area = screen.work_area;
                    let (w, h) = (size.0.min(area.w), size.1.min(area.h));
                    let corrected_position =
                        (area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0);
                    ui.set_window_position(corrected_position.0, corrected_position.1);
                    ui.set_window_size(w, h);
                    position = Some(corrected_position);
                }
            }
            if self.fullscreen && cfg!(target_os = "macos") {
                ui.set_fullscreen(true);
                return false;
            }
            if self.maximized {
                ui.set_window_maximized(true);
                return false;
            }
        }
        let previous = *self;
        self.fullscreen = cfg!(target_os = "macos") && ui.title_bar_insets() == Default::default();
        self.maximized = !self.fullscreen && ui.window_maximized();
        if !self.maximized && !self.fullscreen && size.0 > 0.0 && size.1 > 0.0 {
            self.position = position.or(self.position);
            self.size = Some(size);
        }
        *self != previous
    }
}
