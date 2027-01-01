mod protocol;
mod state;
#[cfg(test)]
mod tests;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use url::Url;

use self::protocol::{PROTOCOL, is_dark_theme};
pub(crate) use self::protocol::{navigation_allowed, parse_callback_url, protocol};
pub(crate) use self::state::CaptchaTicket;
pub use self::state::OopzCaptchaState;
use self::state::{Guard, WINDOW_LABEL, ensure_closed, schedule_destroy};
use crate::captcha::{WINDOW_HEIGHT, WINDOW_WIDTH, centered_position};
use crate::error::{AppError, AppResult};

fn captcha_window_builder<'a>(
    app: &'a AppHandle,
    url: &Url,
    generation: u64,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let nav_app = app.clone();
    let builder =
        WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::CustomProtocol(url.clone()))
            .title("人机验证")
            .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .focused(true)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_navigation(move |target| {
                if let Some(res) = parse_callback_url(target) {
                    let st = nav_app.state::<OopzCaptchaState>();
                    st.resolve(generation, res);
                    if st.is_current(generation) {
                        schedule_destroy(&nav_app, generation);
                    }
                    return false;
                }
                navigation_allowed(target)
            });

    if let Some((x, y)) = centered_position(app) {
        builder.position(x, y)
    } else {
        builder.center()
    }
}

pub(crate) async fn verify(app: &AppHandle, state: &OopzCaptchaState) -> AppResult<CaptchaTicket> {
    let _life = state.lifecycle.lock().await;
    ensure_closed(app, state).await?;
    let (tx, rx) = oneshot::channel();
    let generation = state.start(tx)?;

    let mut guard = Guard {
        app: app.clone(),
        generation,
        armed: true,
    };

    let dark = is_dark_theme(app, None);
    let url_str = format!(
        "{PROTOCOL}://localhost/?theme={}",
        if dark { "dark" } else { "light" }
    );
    let url: Url = url_str
        .parse()
        .map_err(|_| AppError::Other("验证页地址无效".into()))?;

    let builder = match app.get_webview_window("main") {
        Some(main) => match captcha_window_builder(app, &url, generation).parent(&main) {
            Ok(b) => b.skip_taskbar(true),
            Err(e) => {
                log::warn!("绑定人机验证父窗体失败，回退为独立窗口：{e}");
                captcha_window_builder(app, &url, generation)
            }
        },
        None => captcha_window_builder(app, &url, generation),
    };

    let window = builder
        .build()
        .map_err(|e| AppError::Other(format!("无法打开人机验证窗口：{e}")))?;

    let evt_app = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            let st = evt_app.state::<OopzCaptchaState>();
            st.resolve(generation, Err(AppError::Cancelled));
            st.notify_closed();
        }
    });

    let res = rx.await.unwrap_or(Err(AppError::Cancelled));
    guard.armed = false;
    res
}
