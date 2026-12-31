//! Colours, and making sure that text can be read on them.

pub type Rgb = [u8; 3];

const WHITE: Rgb = [255, 255, 255];
const BLACK: Rgb = [0, 0, 0];
/// VlyGet's own, for apps without one.
const BLUE: Rgb = [0x02, 0x84, 0xc7];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub is_dark: bool,
    pub page: Rgb,
    pub footer: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub soft: Rgb,
    pub good: Rgb,
    pub bad: Rgb,
    pub note: Rgb,
    pub note_lead: Rgb,
    pub button: Rgb,
    pub main: Rgb,
    pub on_main: Rgb,
}

const LIGHT: Theme = Theme {
    is_dark: false,
    page: [0xf3, 0xf3, 0xf3],
    footer: [0xe9, 0xe9, 0xe9],
    line: [0xd8, 0xd8, 0xd8],
    text: [0x1b, 0x1b, 0x1b],
    soft: [0x5c, 0x5c, 0x5c],
    good: [0x0f, 0x6b, 0x2e],
    bad: [0xa4, 0x26, 0x2c],
    note: [0xff, 0xf3, 0xd6],
    note_lead: [0x7a, 0x4a, 0x00],
    button: [0xfb, 0xfb, 0xfb],
    main: BLUE,
    on_main: WHITE,
};

const DARK: Theme = Theme {
    is_dark: true,
    page: [0x20, 0x20, 0x20],
    footer: [0x1a, 0x1a, 0x1a],
    line: [0x3b, 0x3b, 0x3b],
    text: [0xf5, 0xf5, 0xf5],
    soft: [0xbd, 0xbd, 0xbd],
    good: [0x7f, 0xd9, 0x9a],
    bad: [0xff, 0x99, 0xa4],
    note: [0x3a, 0x2f, 0x16],
    note_lead: [0xff, 0xd4, 0x79],
    button: [0x33, 0x33, 0x33],
    main: BLUE,
    on_main: WHITE,
};

impl Theme {
    pub fn new(is_dark: bool, accent: Option<Rgb>) -> Self {
        let theme = if is_dark { DARK } else { LIGHT };
        let main = visible_on(accent.unwrap_or(BLUE), theme.footer, is_dark);
        Self { main, on_main: text_on(main), ..theme }
    }
}

/// How bright it looks, from 0 to 1.
fn luminance(color: Rgb) -> f64 {
    let [r, g, b] = color.map(|part| {
        let part = f64::from(part) / 255.0;
        if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// As in the accessibility guidelines (WCAG): 4.5 is enough for text, and 3 for the shape of a button.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// White or black. One of them always has a contrast of at least 4.5.
pub fn text_on(color: Rgb) -> Rgb {
    if contrast(color, WHITE) >= 4.5 { WHITE } else { BLACK }
}

pub fn mix(a: Rgb, b: Rgb, part_of_b: f64) -> Rgb {
    std::array::from_fn(|i| (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * part_of_b).round() as u8)
}

/// While the mouse is on a button, or presses it.
pub fn shade(color: Rgb, behind: Rgb, is_pressed: bool) -> Rgb {
    mix(color, behind, if is_pressed { 0.25 } else { 0.12 })
}

/// Changed as little as needed to stand out from what's behind it.
fn visible_on(color: Rgb, behind: Rgb, is_dark: bool) -> Rgb {
    let towards = if is_dark { WHITE } else { BLACK };
    let steps = (0..=20).map(|step| mix(color, towards, f64::from(step) / 20.0));
    steps.into_iter().find(|color| contrast(*color, behind) >= 3.0).unwrap_or(towards)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_can_be_read() {
        for is_dark in [false, true] {
            for index in 0..18 * 18 * 18u32 {
                let accent = [index % 18, index / 18 % 18, index / 324].map(|part| (part * 15) as u8);
                let theme = Theme::new(is_dark, Some(accent));
                assert!(contrast(theme.main, theme.on_main) >= 4.5, "{accent:?} {theme:?}");
                assert!(contrast(theme.main, theme.footer) >= 3.0, "{accent:?} {theme:?}");
                for is_pressed in [false, true] {
                    let shade = shade(theme.main, theme.footer, is_pressed);
                    assert!(contrast(shade, text_on(shade)) >= 4.5, "{accent:?}");
                }
            }
        }
    }

    #[test]
    fn our_own_colors_can_be_read() {
        for theme in [Theme::new(false, None), Theme::new(true, None)] {
            for color in [theme.text, theme.soft, theme.good, theme.bad] {
                assert!(contrast(color, theme.page) >= 4.5, "{color:?} {theme:?}");
            }
            assert!(contrast(theme.text, theme.note) >= 4.5 && contrast(theme.note_lead, theme.note) >= 4.5);
            assert!(contrast(theme.text, theme.button) >= 4.5);
        }
        // A colour that's fine already stays as it is.
        assert_eq!(Theme::new(false, Some([0x84, 0x50, 0xa0])).main, [0x84, 0x50, 0xa0]);
    }
}
