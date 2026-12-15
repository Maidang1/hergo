//! The window's corner system.

/// The window's corner system. Following Apple's concentric design, every
/// nested surface derives its radius from the one around it: an inner radius
/// is the outer radius less the inset between them, so the curves share one
/// center and no square corner sits inside a round one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// The system's own window corner radius.
    pub window: f32,
    /// The inset between the window edge and its panels, and between
    /// neighboring panels.
    pub gap: f32,
    /// Rounds the floating sidebar and content panels.
    pub panel: f32,
    /// Rounds a list row inset by [`Shape::gap`] inside a panel.
    pub row: f32,
    /// Rounds the inner corners of split terminal cards.
    pub card: f32,
    /// `popover` rounds menus and popovers; `menu_item` the items inset in
    /// them.
    pub popover: f32,
    pub menu_item: f32,
    /// Rounds modal sheets and panels floating over the content.
    pub dialog: f32,
}

/// The inset between a popover's edge and its items.
pub const MENU_PADDING: f32 = 4.0;

/// Derives the corner system from the window's corner radius.
pub fn shapes(window: f32) -> Shape {
    const GAP: f32 = 8.0;
    const POPOVER: f32 = 12.0;
    let panel = 10.0_f32.max(window - GAP);
    Shape {
        window,
        gap: GAP,
        panel,
        row: 6.0_f32.max(panel - GAP),
        card: 8.0_f32.max(panel - GAP),
        popover: POPOVER,
        menu_item: POPOVER - MENU_PADDING,
        dialog: 16.0_f32.max(panel),
    }
}

/// The corner system for the running system's windows.
pub fn system_shapes() -> Shape {
    shapes(window_corner_radius())
}

/// The corner radius of a window with a toolbar, as this app's inset title
/// bar has: macOS 26 rounds such windows far more than earlier releases did.
pub fn window_corner_radius() -> f32 {
    const DEFAULT: f32 = 10.0;
    #[cfg(target_os = "macos")]
    {
        let Some(major) = macos_major_version() else {
            return DEFAULT;
        };
        if major >= 26 {
            return 26.0;
        }
    }
    DEFAULT
}

/// The macOS release's major version, as `kern.osproductversion` names it.
#[cfg(target_os = "macos")]
fn macos_major_version() -> Option<u32> {
    use std::ffi::{c_char, c_int, c_void};

    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    let name = c"kern.osproductversion";
    let mut value = [0u8; 32];
    let mut length = value.len();
    // SAFETY: `name` is NUL-terminated and `value` stays allocated and may be
    // written for `length` bytes. Nothing is written to the kernel: `newp` is
    // null and `newlen` is zero.
    let status = unsafe {
        sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 || length > value.len() {
        return None;
    }
    let version = &value[..length];
    let end = version
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(version.len());
    std::str::from_utf8(&version[..end])
        .ok()?
        .split('.')
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_concentric() {
        for window in [10.0, 26.0] {
            let s = shapes(window);
            if window == 26.0 {
                assert!(
                    s.panel == window - s.gap && s.row == s.panel - s.gap,
                    "nested radii are not concentric: {s:?}"
                );
            }
            assert_eq!(
                s.menu_item,
                s.popover - MENU_PADDING,
                "menu items not concentric with their popover: {s:?}"
            );
            assert!(
                s.row > 0.0 && s.panel >= s.row && s.card > 0.0,
                "degenerate radii: {s:?}"
            );
        }
    }

    #[test]
    fn shapes_keep_a_minimum_at_small_windows() {
        let small = shapes(0.0);
        assert_eq!(small.gap, 8.0);
        assert_eq!(small.panel, 10.0);
        assert_eq!(small.row, 6.0);
        assert_eq!(small.card, 8.0);
        assert_eq!(small.popover, 12.0);
        assert_eq!(small.menu_item, 8.0);
        assert_eq!(small.dialog, 16.0);

        let large = shapes(26.0);
        assert_eq!(large.panel, 18.0);
        assert_eq!(large.row, 10.0);
        assert_eq!(large.card, 10.0);
        assert_eq!(large.dialog, 18.0);
        assert_eq!(large.window, 26.0);

        let huge = shapes(40.0);
        assert_eq!(
            (huge.panel, huge.row, huge.card, huge.dialog),
            (32.0, 24.0, 24.0, 32.0)
        );
    }

    #[test]
    fn the_system_shapes_follow_the_system_window_radius() {
        let radius = window_corner_radius();
        assert!(
            radius == 10.0 || radius == 26.0,
            "unexpected window radius {radius}"
        );
        assert_eq!(system_shapes(), shapes(radius));
        #[cfg(target_os = "macos")]
        {
            // macOS 26 rounds windows far more than earlier releases did.
            let major = macos_major_version().expect("kern.osproductversion reads");
            assert_eq!(radius, if major >= 26 { 26.0 } else { 10.0 });
        }
    }
}
