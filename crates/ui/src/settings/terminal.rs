use super::{
    Field, card, column, heading, muted, row, segmented_item, segmented_track, text_field, toggle,
};
use crate::state::{SettingsProps, UiAction, UiCommandSink, emit};
use gpui::{Animation, AnimationExt as _, AnyElement, App, Window, div, prelude::*, px};
use herdr_prefs::Settings;

#[derive(Clone, Copy)]
enum Number {
    Size,
    Weight,
    Height,
    Contrast,
}

fn set_number(settings: &mut Settings, kind: Number, text: &str) -> bool {
    let Ok(value) = text.trim().parse::<f32>() else {
        return false;
    };
    let (min, max) = match kind {
        Number::Size => (8., 48.),
        Number::Weight => (100., 900.),
        Number::Height => (1., 2.),
        Number::Contrast => (1., 21.),
    };
    if !value.is_finite()
        || !(min..=max).contains(&value)
        || matches!(kind, Number::Weight) && value.fract() != 0.
    {
        return false;
    }
    match kind {
        Number::Size => settings.font_size = value,
        Number::Weight => settings.font_weight = value as i32,
        Number::Height => settings.line_height = value,
        Number::Contrast => settings.minimum_contrast = value,
    }
    true
}

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let mut typography = card(&props.theme).child(heading("Typography"));
    let current = props.settings.clone();
    let target = sink.clone();
    typography = typography.child(text_field(
        Field {
            id: "terminal-font".into(),
            label: "Font family",
            value: &props.settings.font_family,
            placeholder: "System monospaced",
            disabled: props.busy,
            autofocus: false,
        },
        window,
        cx,
        move |value, window, cx| {
            let mut next = current.clone();
            next.font_family = value;
            emit(&target, UiAction::UpdateSettings(next), window, cx);
        },
        None,
    ));
    let mut num_fields: Vec<AnyElement> = [
        (
            "size",
            "Font size · 8–48 pt",
            props.settings.font_size.to_string(),
            Number::Size,
        ),
        (
            "weight",
            "Font weight · 100–900",
            props.settings.font_weight.to_string(),
            Number::Weight,
        ),
        (
            "height",
            "Line height · 1–2",
            props.settings.line_height.to_string(),
            Number::Height,
        ),
        (
            "contrast",
            "Minimum contrast · 1–21",
            props.settings.minimum_contrast.to_string(),
            Number::Contrast,
        ),
    ]
    .into_iter()
    .map(|(id, label, value, kind)| {
        let current = props.settings.clone();
        let target = sink.clone();
        div()
            .flex_1()
            .min_w_0()
            .child(text_field(
                Field {
                    id: format!("terminal-{id}"),
                    label,
                    value: &value,
                    placeholder: label,
                    disabled: props.busy,
                    autofocus: false,
                },
                window,
                cx,
                move |value, window, cx| {
                    let mut next = current.clone();
                    if set_number(&mut next, kind, &value) {
                        emit(&target, UiAction::UpdateSettings(next), window, cx);
                    }
                },
                None,
            ))
            .into_any_element()
    })
    .collect();
    let row2_right = num_fields.pop().unwrap();
    let row2_left = num_fields.pop().unwrap();
    let row1_right = num_fields.pop().unwrap();
    let row1_left = num_fields.pop().unwrap();
    typography = typography
        .child(row().gap_3().child(row1_left).child(row1_right))
        .child(row().gap_3().child(row2_left).child(row2_right));
    let font = if props.settings.font_family.is_empty() {
        "Menlo"
    } else {
        &props.settings.font_family
    };
    let line_scale = if (props.settings.line_height - 1.0).abs() < 0.01 {
        1.22
    } else {
        props.settings.line_height
    };
    let cursor_h = px(props.settings.font_size.max(10.));
    let cursor_w = px((props.settings.font_size * 0.6).max(6.));
    let cursor_color = gpui::Hsla::from(props.theme.palette.accent);
    let cursor_shape = match props.settings.cursor.as_str() {
        "bar" => div().w(px(2.)).h(cursor_h).bg(cursor_color),
        "underline" => div()
            .w(cursor_w)
            .h(cursor_h)
            .flex()
            .items_end()
            .child(div().w_full().h(px(2.)).bg(cursor_color)),
        _ => div()
            .w(cursor_w)
            .h(cursor_h)
            .rounded(px(1.))
            .bg(cursor_color),
    };
    let cursor_preview = if props.settings.cursor_blink {
        cursor_shape
            .with_animation(
                "settings-preview-cursor-blink",
                Animation::new(crate::motion::CURSOR_BLINK_PERIOD)
                    .repeat_synced()
                    .with_steps(2),
                |el, delta| el.opacity(if delta < 0.5 { 1.0 } else { 0.0 }),
            )
            .into_any_element()
    } else {
        cursor_shape.into_any_element()
    };
    typography = typography
        .child(muted(
            &props.theme,
            "Enter values within the displayed range; incomplete or invalid values are not applied.",
        ))
        .child(
            column()
                .p_3()
                .rounded(px(8.))
                .bg(props.theme.palette.content.to_rgba())
                .border_1()
                .border_color(props.theme.palette.border)
                .font_family(font.to_owned())
                .text_size(px(props.settings.font_size))
                .font_weight(gpui::FontWeight(props.settings.font_weight as f32))
                .line_height(gpui::relative(line_scale))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child("$ printf 'Hello, Herdr\\n'")
                        .child(cursor_preview),
                )
                .child("0123456789  Il1 O0 {} [] →"),
        );
    let cursor = segmented_track(&props.theme).children(
        [
            ("block", "Block"),
            ("bar", "Bar"),
            ("underline", "Underline"),
        ]
        .into_iter()
        .map(|(style, label)| {
            segmented_item(
                props,
                sink,
                &format!("cursor-{style}"),
                label,
                props.settings.cursor == style,
                |s| s.cursor = style.into(),
            )
        }),
    );
    let startup = segmented_track(&props.theme).children(
        [
            ("auto", "Automatic"),
            ("herdr", "Full app"),
            ("plain", "Plain terminal"),
        ]
        .into_iter()
        .map(|(mode, label)| {
            segmented_item(
                props,
                sink,
                &format!("startup-{mode}"),
                label,
                props.settings.startup_mode == mode,
                |s| s.startup_mode = mode.into(),
            )
        }),
    );
    column()
        .child(typography)
        .child(
            card(&props.theme)
                .child(heading("Cursor and keyboard"))
                .child(
                    row()
                        .justify_between()
                        .child(div().text_size(px(13.)).child("Cursor style"))
                        .child(cursor),
                )
                .child(toggle(
                    props,
                    sink,
                    "cursor-blink",
                    "Blink cursor",
                    props.settings.cursor_blink,
                    |s| s.cursor_blink = !s.cursor_blink,
                ))
                .child(toggle(
                    props,
                    sink,
                    "option-alt",
                    "Use Option as Alt / Meta",
                    props.settings.option_as_alt,
                    |s| s.option_as_alt = !s.option_as_alt,
                ))
                .child(toggle(
                    props,
                    sink,
                    "copy-selection",
                    "Copy on selection",
                    props.settings.copy_on_select,
                    |s| s.copy_on_select = !s.copy_on_select,
                )),
        )
        .child(
            card(&props.theme).child(
                row()
                    .justify_between()
                    .child(
                        column()
                            .gap_1()
                            .child(heading("Startup"))
                            .child(muted(&props.theme, "Choose how new windows launch.")),
                    )
                    .child(startup),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_preferences_reject_nonfinite_out_of_range_and_partial_values() {
        let mut settings = Settings::default();
        let original = settings.clone();
        for invalid in ["NaN", "inf", "", "-", "49", "7"] {
            assert!(!set_number(&mut settings, Number::Size, invalid));
        }
        assert_eq!(settings, original);
        assert!(!set_number(&mut settings, Number::Weight, "400.5"));
        assert!(!set_number(&mut settings, Number::Height, "2.1"));
        assert!(set_number(&mut settings, Number::Size, " 48 "));
        assert!(set_number(&mut settings, Number::Contrast, "4.5"));
        assert_eq!(settings.font_size, 48.);
    }
}
