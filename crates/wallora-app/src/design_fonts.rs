// Salted Flutters Polaris, unmodified. See assets/polaris/LICENSE.txt.
pub const POLARIS_REGULAR: &[u8] =
    include_bytes!("../assets/polaris/SaltedFluttersPolaris-Regular.otf");
pub const POLARIS_MEDIUM: &[u8] =
    include_bytes!("../assets/polaris/SaltedFluttersPolaris-Medium.otf");
pub const POLARIS_SEMIBOLD: &[u8] =
    include_bytes!("../assets/polaris/SaltedFluttersPolaris-Semibold.otf");

#[cfg(test)]
pub fn register_for_headless_tests() {
    use iced::advanced::graphics::text::font_system;
    use std::{borrow::Cow, sync::Once};

    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        let mut fonts = font_system().write().expect("font system");
        for weight in [POLARIS_REGULAR, POLARIS_MEDIUM, POLARIS_SEMIBOLD] {
            fonts.load_font(Cow::Borrowed(weight));
        }
    });
}
