use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::http::Response;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use url::Url;

use super::captcha::{CALLBACK, Challenge, Resources};
use crate::captcha::{WINDOW_HEIGHT, WINDOW_WIDTH, centered_position, is_dark};
use crate::error::{AppError, AppResult};

const SCHEME: &str = "kook-captcha";
const TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Default)]
struct Page(Mutex<Option<(String, Resources)>>);

impl Page {
    fn serve(&self, label: &str, path: &str) -> Response<Vec<u8>> {
        let missing = || {
            Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap_or_default()
        };
        let Ok(current) = self.0.lock() else {
            return missing();
        };
        let Some((_, assets)) = current.as_ref().filter(|(key, _)| key == label) else {
            return missing();
        };
        let (bytes, mime): (&[u8], _) = match path {
            "/" | "" => (assets.html.as_bytes(), "text/html; charset=utf-8"),
            "/captcha.js" => (
                include_bytes!("../../../src/webviews/kookCaptcha.js"),
                "application/javascript; charset=utf-8",
            ),
            "/captcha.css" => (
                include_bytes!("../../../src/webviews/kookCaptcha.css"),
                "text/css; charset=utf-8",
            ),
            _ => return missing(),
        };
        let mut response = Response::builder()
            .header("Content-Type", mime)
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Referrer-Policy", "no-referrer");
        if matches!(path, "/" | "") {
            response = response
                .header("Content-Security-Policy", &assets.policy)
                .header(
                    "Permissions-Policy",
                    "camera=(), microphone=(), geolocation=(), display-capture=()",
                );
        }
        response.body(bytes.to_vec()).unwrap_or_default()
    }
}

pub(crate) fn protocol(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .manage(Page::default())
        .register_uri_scheme_protocol(SCHEME, |ctx, request| {
            ctx.app_handle()
                .state::<Page>()
                .serve(ctx.webview_label(), request.uri().path())
        })
}

fn allowed(url: &Url) -> bool {
    matches!(
        url.as_str(),
        "kook-captcha://localhost/" | "https://kook-captcha.localhost/" | "about:blank"
    )
}

struct WindowGuard {
    app: AppHandle,
    label: String,
}

impl Drop for WindowGuard {
    fn drop(&mut self) {
        let page = self.app.state::<Page>();
        if let Ok(mut current) = page.0.lock()
            && current.as_ref().is_some_and(|(key, _)| key == &self.label)
        {
            *current = None;
        }
        if let Some(window) = self.app.get_webview_window(&self.label) {
            let _ = window.destroy();
        }
    }
}

pub(crate) async fn show(app: &AppHandle, challenge: &Challenge) -> AppResult<Url> {
    let label = format!("kook-captcha-{}", rand::random::<u64>());
    let url = Url::parse("kook-captcha://localhost/")
        .map_err(|_| AppError::Other("验证页地址无效".into()))?;
    let (tx, rx) = oneshot::channel();
    let reply = Arc::new(Mutex::new(Some(tx)));
    let nav = reply.clone();
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::CustomProtocol(url))
        .title("KOOK 安全验证")
        .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .focused(true)
        .incognito(true)
        .use_https_scheme(true)
        .disable_drag_drop_handler()
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .on_navigation(move |target| {
            if target.scheme() == "https" && target.host_str() == Some(CALLBACK) {
                if let Ok(mut pending) = nav.lock()
                    && let Some(tx) = pending.take()
                {
                    let _ = tx.send(target.clone());
                }
                return false;
            }
            allowed(target)
        });
    if let Some((x, y)) = centered_position(app) {
        builder = builder.position(x, y);
    } else {
        builder = builder.center();
    }
    if let Some(main) = app.get_webview_window("main") {
        builder = builder
            .parent(&main)
            .map_err(|_| AppError::Other("无法打开 KOOK 验证窗口".into()))?
            .skip_taskbar(true);
    }
    *app.state::<Page>()
        .0
        .lock()
        .map_err(|_| AppError::Cancelled)? =
        Some((label.clone(), challenge.resources(is_dark(app))));
    let _guard = WindowGuard {
        app: app.clone(),
        label,
    };
    let window = builder
        .build()
        .map_err(|_| AppError::Other("无法打开 KOOK 验证窗口".into()))?;
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed)
            && let Ok(mut pending) = reply.lock()
        {
            pending.take();
        }
    });
    tokio::time::timeout(TIMEOUT, rx)
        .await
        .map_err(|_| AppError::Other("KOOK 验证超时，请重新获取验证码".into()))?
        .map_err(|_| AppError::Cancelled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(windows)]
    #[test]
    #[ignore = "needs an interactive WebView2 desktop and the public verification SDK"]
    fn windows_challenge_can_load_cancel_and_reopen() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        let app = protocol(tauri::Builder::default().any_thread())
            .manage(Mutex::new(crate::theme::Snapshot {
                mode: crate::theme::Mode::Light,
                revision: 0,
                backdrop: false,
            }))
            .setup(move |app| {
                WebviewWindowBuilder::new(
                    app,
                    "main",
                    WebviewUrl::External(Url::parse("about:blank")?),
                )
                .visible(false)
                .build()?;
                let app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let handle = app.clone();
                    let result = tokio::time::timeout(
                        Duration::from_secs(90),
                        tokio::spawn(async move { check_cancel(&handle).await }),
                    )
                    .await;
                    let _ = tx.send(result);
                    app.exit(0);
                });
                Ok(())
            })
            .build(context)
            .unwrap();
        app.run_return(|_, _| {});
        rx.recv().unwrap().unwrap().unwrap().unwrap();
    }

    #[cfg(windows)]
    async fn check_cancel(app: &AppHandle) -> Result<(), String> {
        let api = crate::kook::api::Api::new(None).map_err(|_| "HTTP initialization failed")?;
        let settings = api
            .get("/api/v3/user/settings", &[] as &[(&str, &str)])
            .await
            .map_err(|_| "Could not load public verification settings")?;
        let challenge = Challenge::from_settings(&settings)?;
        for _ in 0..2 {
            let cancel = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    for (label, w) in app.webview_windows() {
                        if label.starts_with("kook-captcha-") {
                            let _ = w.eval(include_str!(
                                "../../../src/webviews/__tests__/cancelKookCaptcha.js"
                            ));
                        }
                    }
                }
            };
            let url = tokio::select! {
                result = show(app,&challenge) => result.map_err(|err|err.to_string())?,
                () = cancel => unreachable!(),
            };
            if challenge.result(&url)?.is_some() {
                return Err("Expected cancellation".to_owned());
            }
            if app.state::<Page>().0.lock().unwrap().is_some() {
                return Err("Verification resources were not released".to_owned());
            }
        }
        Ok(())
    }

    #[test]
    fn challenge_assets_are_scoped_to_one_window() {
        let challenge = Challenge::from_settings(&json!({"captcha_instance":12})).unwrap();
        let page = Page(Mutex::new(Some((
            "active".to_owned(),
            challenge.resources(false),
        ))));
        for path in ["/", "/captcha.js", "/captcha.css"] {
            let response = page.serve("active", path);
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], "no-store");
            assert_eq!(page.serve("main", path).status(), 404);
            assert_eq!(page.serve("previous", path).status(), 404);
        }
        assert_eq!(page.serve("active", "/settings").status(), 404);
        let page = page.serve("active", "/");
        let policy = page.headers()["content-security-policy"].to_str().unwrap();
        assert!(policy.contains("default-src 'none'"));
        assert!(!policy.contains("ipc:"));
        assert!(!policy.contains("unsafe-eval"));
    }

    #[test]
    fn navigation_excludes_remote_pages_and_other_application_windows() {
        let ok = |url: &str| allowed(&Url::parse(url).unwrap());
        assert!(ok("kook-captcha://localhost/"));
        assert!(ok("https://kook-captcha.localhost/"));
        for url in [
            "https://turing.captcha.qcloud.com/TCaptcha.js",
            "https://cstaticdun.126.net/",
            "https://probe.nstool.netease.com/ip.js",
            "https://kook-captcha.localhost.example.org/",
            "kook-captcha://other/",
            "https://kook-captcha.localhost/captcha.js",
            "https://kook-captcha.localhost:8888/",
            "https://a@kook-captcha.localhost/",
            "https://kook-verify.localhost/",
            "https://tauri.localhost/",
            "file:///tmp/login",
        ] {
            assert!(!ok(url));
        }
    }
}
