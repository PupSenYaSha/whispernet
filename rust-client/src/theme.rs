use egui::Color32;

/// Цветовая палитра, повторяющая текущий WhisperNet (dark theme)
pub struct Theme;

impl Theme {
    pub const BG_PRIMARY: Color32 = Color32::from_rgb(18, 18, 22);      // #121216
    pub const BG_SECONDARY: Color32 = Color32::from_rgb(24, 24, 29);    // #18181d
    pub const BG_TERTIARY: Color32 = Color32::from_rgb(30, 30, 36);     // #1e1e24
    pub const BORDER_DEFAULT: Color32 = Color32::from_rgb(45, 45, 55);  // #2d2d37
    pub const FG_PRIMARY: Color32 = Color32::from_rgb(240, 240, 245);   // #f0f0f5
    pub const FG_SECONDARY: Color32 = Color32::from_rgb(160, 160, 175); // #a0a0af
    pub const FG_MUTED: Color32 = Color32::from_rgb(100, 100, 115);     // #646473
    pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(88, 166, 255); // #58a6ff
    pub const ACCENT_TEXT: Color32 = Color32::from_rgb(0, 0, 0);        // текст на акценте
    pub const STATUS_ERROR: Color32 = Color32::from_rgb(248, 81, 73);   // #f85149
    pub const PANEL_BORDER: Color32 = Color32::from_rgb(40, 40, 48);

    pub fn style(ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.visuals.panel_fill = Theme::BG_SECONDARY;
        style.visuals.widgets.noninteractive.bg_fill = Theme::BG_TERTIARY;
        style.visuals.widgets.inactive.bg_fill = Theme::BG_TERTIARY;
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(40, 40, 48);
        style.visuals.widgets.active.bg_fill = Color32::from_rgb(55, 55, 65);
        style.visuals.widgets.open.bg_fill = Theme::ACCENT_PRIMARY;
        style.visuals.selection.bg_fill = Theme::ACCENT_PRIMARY;
        style.visuals.selection.stroke = egui::Stroke::new(0.0_f32, Color32::TRANSPARENT);
        style.visuals.faint_bg_color = Theme::BG_TERTIARY;
        style.visuals.extreme_bg_color = Theme::BG_PRIMARY;
        style.visuals.code_bg_color = Theme::BG_TERTIARY;
        style.visuals.window_stroke = egui::Stroke::new(1.0_f32, Theme::PANEL_BORDER);
        style.visuals.window_rounding = egui::Rounding::same(8.0);
        style.visuals.window_shadow = egui::epaint::Shadow {
            offset: egui::vec2(0.0, 4.0),
            blur: 8.0,
            spread: 1.0,
            color: Color32::from_black_alpha(80),
        };
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(16.0, 10.0);
        style.text_styles.get_mut(&egui::TextStyle::Heading).unwrap().size = 22.0;
        style.text_styles.get_mut(&egui::TextStyle::Body).unwrap().size = 15.0;
        style.text_styles.get_mut(&egui::TextStyle::Small).unwrap().size = 13.0;
        ctx.set_style(style);
    }
}
