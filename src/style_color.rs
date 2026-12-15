use cpui::{Color, CursorIcon, Key, Popover, Rect, Sizing, Ui};
use giorgio_workbench::mindmap_theme::MindMapPalette;

pub(crate) fn format_rgba(color: Color) -> String {
    format!(
        "{}{:02x}",
        crate::color_hex(color),
        (color.a * 255.0).round() as u8
    )
}

pub(crate) fn format_color(color: Color) -> String {
    if color.a < 1.0 {
        format_rgba(color)
    } else {
        crate::color_hex(color)
    }
}

fn color_tiles(ui: &mut Ui<'_>, colors: &[Color], current: Option<Color>) -> Option<Color> {
    let mut selected = None;
    ui.grid_cols(9).w_fill().gap(3).children(|ui| {
        for &color in colors {
            let active = Some(color) == current;
            let response = ui
                .canvas(Sizing::FILL, 28)
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(format_color(color))
                .aria_value(if active { "已选择" } else { "未选择" })
                .keys(&[Key::Space, Key::Enter])
                .paint(|p| {
                    let (w, h) = p.size();
                    let theme = *p.theme();
                    p.rect(
                        Rect::new(0.0, 0.0, w, h),
                        if active || p.response().hovered() {
                            theme.foreground
                        } else {
                            theme.border
                        },
                    );
                    let inset = if active { 2.0 } else { 1.0 };
                    p.rect(
                        Rect::new(inset, inset, w - inset * 2.0, h - inset * 2.0),
                        color,
                    );
                });
            if response.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if response.clicked()
                || ui.key_pressed_on(&response, Key::Space)
                || ui.key_pressed_on(&response, Key::Enter)
            {
                selected = Some(color);
            }
        }
    });
    selected
}

pub(crate) fn style_color(
    ui: &mut Ui<'_>,
    (label, opacity_label): (&str, &str),
    color: &mut Color,
    disabled: bool,
    mixed: bool,
    palette: MindMapPalette,
    recent: &mut Vec<Color>,
) -> (bool, bool) {
    let trigger = ui
        .canvas(Sizing::FILL, 28)
        .rounded(5)
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .keys(&[Key::Space, Key::Enter])
        .paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            p.rounded(Rect::new(0.0, 0.0, w, h), 5.0, theme.border);
            let swatch = Rect::new(1.0, 1.0, w - 2.0, h - 2.0);
            p.rounded(swatch, 4.0, theme.surface);
            p.rounded(
                swatch,
                4.0,
                if disabled || mixed {
                    theme.secondary
                } else {
                    *color
                },
            );
            if mixed {
                let font = cpui::Font::ui(12.0);
                p.text(
                    font,
                    ((w - p.measure(font, "混合")) / 2.0, (h - 16.0) / 2.0),
                    "混合",
                    theme.foreground,
                );
            }
        });
    if disabled {
        return (false, false);
    }
    if trigger.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    color_popover(
        ui.popover(&trigger),
        (label, opacity_label),
        color,
        mixed,
        Some(palette),
        recent,
        false,
    )
}

pub(crate) fn color_popover(
    popover: Popover<'_, '_>,
    (label, opacity_label): (&str, &str),
    color: &mut Color,
    mixed: bool,
    palette: Option<MindMapPalette>,
    recent: &mut Vec<Color>,
    close_on_pick: bool,
) -> (bool, bool) {
    let before = *color;
    let mut changed = false;
    let mut reset = false;
    popover.w(312).children(|ui| {
        let mut picked = false;
        let colors = [
            0xffffff, 0xeeeeee, 0xd2d2d2, 0xadadad, 0x999999, 0x666666, 0x333333, 0x111111,
            0x000000, 0xffdf32, 0xff9295, 0x8cdd9b, 0x00dbc6, 0x8bdaf3, 0x4cc3f1, 0x7e87c8,
            0xb669cb, 0xffa8d7, 0xffbf00, 0xff4b50, 0x25cf46, 0x00a99d, 0x25bad5, 0x07a9e5,
            0x3f4eb6, 0x9a25ae, 0xe886bd, 0xffa000, 0xff4800, 0x19a51b, 0x00847c, 0x0098b8,
            0x008acf, 0x303e9b, 0x7a209d, 0xcc3e8c, 0xff7100, 0xe62429, 0x138522, 0x005b59,
            0x005469, 0x075b99, 0x231f7d, 0x4d1684, 0xa23d79,
        ]
        .map(Color::hex);
        let current = (!mixed).then_some(color.alpha(1.0));
        if let Some(preset) = color_tiles(ui, &colors, current) {
            picked = true;
            *color = preset.alpha(color.a);
        }
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            ui.color_picker(color)
                .alpha()
                .aria_label(format!("自定义{label}"));
            ui.stack().w_fill().center().children(|ui| {
                let mut opacity = (color.a * 100.0).round() as u8;
                let input = ui
                    .number_input(&mut opacity, 0..=100)
                    .steppers_around()
                    .aria_label(opacity_label)
                    .response();
                if input.changed() {
                    color.a = f32::from(opacity) / 100.0;
                }
                if ui.ime_on(&input).is_none() {
                    let theme = ui.theme();
                    ui.row()
                        .w_fill()
                        .mx(theme.control_height + theme.spacing)
                        .h(theme.control_height - theme.spacing)
                        .center()
                        .bg(theme.surface)
                        .children(|ui| {
                            ui.text(format_args!("{opacity}%")).aria_value("");
                        });
                }
            });
        });
        if let Some(palette) = palette {
            ui.separator();
            ui.collapsible("当前风格")
                .default_open(true)
                .children(|ui| {
                    if let Some(preset) = color_tiles(ui, &palette.colors().map(Color::hex), current)
                    {
                        picked = true;
                        *color = preset.alpha(color.a);
                    }
                });
        }
        ui.separator();
        if !recent.is_empty() {
            ui.collapsible("最近使用")
                .default_open(true)
                .children(|ui| {
                    if let Some(preset) = color_tiles(ui, recent, (!mixed).then_some(*color)) {
                        picked = true;
                        *color = preset;
                    }
                });
        }
        reset = ui.button("恢复").ghost().small().clicked();
        if close_on_pick && (picked || reset) {
            ui.close_popover();
        }
        changed = *color != before || (mixed && picked);
        let down = ui.input().down;
        let initial = ui.local_mut(
            "color-edit",
            || None,
            |initial| {
                if changed {
                    initial.get_or_insert(before);
                }
                if down { None } else { initial.take() }
            },
        );
        if let Some(initial) = initial {
            let rgb = crate::color_hex(*color);
            let existing = recent.iter().position(|value| crate::color_hex(*value) == rgb);
            if picked || rgb != crate::color_hex(initial) {
                if let Some(index) = existing {
                    recent.remove(index);
                }
                recent.insert(0, *color);
                recent.truncate(9);
            } else if let Some(index) = existing {
                recent[index].a = color.a;
            }
        }
    });
    (changed, reset)
}
