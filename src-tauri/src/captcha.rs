use tauri::{AppHandle, Manager};

pub(crate) const WINDOW_WIDTH: f64 = 420.0;
pub(crate) const WINDOW_HEIGHT: f64 = 420.0;

fn center_over_main(
    visible: bool,
    minimized: bool,
    scale: f64,
    pos: (i32, i32),
    size: (u32, u32),
    monitors: &[(i32, i32, i32, i32)],
) -> Option<(f64, f64)> {
    if !visible || minimized || !scale.is_finite() || scale <= 0.0 || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let x = f64::from(pos.0) / scale + (f64::from(size.0) / scale - WINDOW_WIDTH) / 2.0;
    let y = f64::from(pos.1) / scale + (f64::from(size.1) / scale - WINDOW_HEIGHT) / 2.0;
    if !monitors.is_empty() {
        #[allow(clippy::cast_possible_truncation)]
        let (px, py, pw) = (
            (x * scale).round() as i32,
            (y * scale).round() as i32,
            (WINDOW_WIDTH * scale).round() as i32,
        );
        if !crate::window_state::reachable(px, py, pw, monitors) {
            return None;
        }
    }
    Some((x, y))
}

pub(crate) fn centered_position(app: &AppHandle) -> Option<(f64, f64)> {
    let main = app.get_webview_window("main")?;
    let visible = main.is_visible().unwrap_or(false);
    let minimized = main.is_minimized().unwrap_or(false);
    let scale = main.scale_factor().ok()?;
    let pos = main.outer_position().ok()?;
    let size = main.outer_size().ok()?;
    let monitors: Vec<_> = main
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            (
                m.position().x,
                m.position().y,
                i32::try_from(m.size().width).unwrap_or(i32::MAX),
                i32::try_from(m.size().height).unwrap_or(i32::MAX),
            )
        })
        .collect();
    center_over_main(
        visible,
        minimized,
        scale,
        (pos.x, pos.y),
        (size.width, size.height),
        &monitors,
    )
}

pub(crate) fn is_dark(app: &AppHandle) -> bool {
    match crate::theme::current(app).map(|s| s.mode) {
        Ok(crate::theme::Mode::Dark) => true,
        Ok(crate::theme::Mode::Light) => false,
        Ok(crate::theme::Mode::System) | Err(_) => app
            .get_webview_window("main")
            .and_then(|w| w.theme().ok())
            .is_some_and(|t| matches!(t, tauri::Theme::Dark)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_over_main_skips_minimized_invisible_and_offscreen_windows() {
        let monitors = [(0, 0, 1920, 1080)];
        assert_eq!(
            center_over_main(true, true, 1.0, (100, 100), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(false, false, 1.0, (100, 100), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (-32000, -32000), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (100, 100), (0, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (100, 100), (1200, 800), &monitors),
            Some((490.0, 290.0))
        );
    }
}
