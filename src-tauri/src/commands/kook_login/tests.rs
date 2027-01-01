use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use super::*;
use crate::commands::reset;
use crate::kook::api::read_http_request;

#[test]
fn requires_consent_and_excludes_overlapping_requests() {
    assert!(phone("10000000000", "+86", false).is_err());
    let login = PhoneLogin::default();
    let mut guard = login.acquire(true).unwrap();
    assert!(login.acquire(false).is_err());
    assert!(login.acquire(true).is_err());
    *guard = Some(Instant::now());
    drop(guard);
    assert!(login.acquire(true).is_err());
    assert!(login.acquire(false).is_ok());
}

#[tokio::test]
async fn changing_method_or_logging_out_invalidates_unfinished_logins() {
    let _guard = crate::audio::denoise::TEST_LOCK.lock().await;
    let state = Mutex::new(AppState::default());
    let qr = begin_kook_login(&state).unwrap();
    state.lock().unwrap().kook_login_qr = Some("fixture".to_owned());
    state.lock().unwrap().pending_qr_token = Some("unconfirmed".into());
    let phone = begin_kook_login(&state).unwrap();
    assert!(state.lock().unwrap().pending_qr_token.is_none());
    assert!(state.lock().unwrap().kook_login_qr.is_none());
    assert!(check_current(&state, qr).is_err());
    let profile = json!({"id":"me"});
    assert!(matches!(
        commit_kook_login(&state, qr, "late".into(), &profile, |_| panic!()),
        Err(AppError::Cancelled)
    ));
    assert!(check_current(&state, phone).is_ok());
    reset(&mut state.lock().unwrap());
    assert!(matches!(
        commit_kook_login(&state, phone, "late".into(), &profile, |_| panic!()),
        Err(AppError::Cancelled)
    ));
    let now = begin_kook_login(&state).unwrap();
    assert!(
        commit_kook_login(&state, now, "failed".into(), &profile, |_| Err(
            AppError::Cancelled
        ))
        .is_err()
    );
    assert!(state.lock().unwrap().token.is_none());
    commit_kook_login(&state, now, "current".into(), &profile, |_| Ok(())).unwrap();
    assert!(begin_kook_login(&state).is_err());
    assert!(commit_kook_login(&state, now, "repeated".into(), &profile, |_| panic!()).is_err());
    assert_eq!(state.lock().unwrap().token.as_deref(), Some("current"));
}

async fn reply(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let text = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(text.as_bytes()).await.unwrap();
}

#[tokio::test]
async fn phone_login_uses_correct_routes_and_only_persists_verified_accounts() {
    let _guard = crate::audio::denoise::TEST_LOCK.lock().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let api = Api::with_base_url_for_test(base.clone(), None).unwrap();
    let server = tokio::spawn(async move {
        for (path, field) in [
            ("phone-verification", "sign2"),
            ("verify-code-login", "code"),
            ("login", "password"),
            ("login", "password"),
        ] {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (method, route, headers, body) = read_http_request(&mut sock).await;
            assert_eq!(method, "POST");
            assert_eq!(route, format!("/api/v2/auth/{path}"));
            assert!(!headers.iter().any(|(key, _)| key == "authorization"));
            let data: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(data["mobile_prefix"], "86");
            assert_eq!(data["mobile"], "10000000000");
            for key in ["sign2", "password", "code"] {
                assert_eq!(data.get(key).is_some(), key == field);
            }
            if field == "sign2" {
                reply(&mut sock, "200 OK", r#"{"code":0}"#).await;
                continue;
            }
            if field == "code" {
                assert_eq!(data["code"], "001234");
            }
            reply(
                &mut sock,
                "200 OK",
                r#"{"data":{"token":"fake-credential"}}"#,
            )
            .await;
            let (mut sock, _) = listener.accept().await.unwrap();
            let (method, route, headers, _) = read_http_request(&mut sock).await;
            assert_eq!(
                (method.as_str(), route.trim_end_matches('?')),
                ("GET", "/api/v3/user/me")
            );
            assert!(
                headers
                    .iter()
                    .any(|(k, v)| k == "authorization" && v == "fake-credential")
            );
            if data["password"] == "invalid-profile" {
                reply(
                    &mut sock,
                    "200 OK",
                    r#"{"code":0,"data":{"mobile":"private"}}"#,
                )
                .await;
            } else {
                reply(&mut sock,"200 OK",r#"{"code":0,"data":{"id":"42","username":"test","token":"private","mobile":"private"}}"#).await;
            }
        }
    });
    let p = phone("10000000000", "+86", true).unwrap();
    let login = PhoneLogin::default();
    assert_eq!(
        submit(&base, p.request_code(json!({"ticket":"fake"})))
            .await
            .unwrap(),
        None
    );
    for form in [p.sms("001234").unwrap(), p.password("  sample  ").unwrap()] {
        let state = Mutex::new(AppState::default());
        let mut saved = String::new();
        let me = sign_in_with(form, &login, &state, &base, &api, |token| {
            token.clone_into(&mut saved);
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(me, json!({"id":"42","username":"test"}));
        assert_eq!(saved, "fake-credential");
        let s = state.lock().unwrap();
        assert_eq!(s.token.as_ref(), Some(&saved));
        assert_eq!(s.gate.me.as_deref(), Some("42"));
        assert_eq!(s.active_platform, Some(crate::platform::Platform::Kook));
    }
    let state = Mutex::new(AppState::default());
    let result = sign_in_with(
        p.password("invalid-profile").unwrap(),
        &login,
        &state,
        &base,
        &api,
        |_| panic!(),
    )
    .await;
    assert!(result.is_err());
    assert!(state.lock().unwrap().token.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn credential_posts_do_not_follow_redirects_or_echo_failures() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let _ = read_http_request(&mut sock).await;
        reply(
            &mut sock,
            "307 Temporary Redirect\r\nLocation: /unexpected",
            r#"{"message":"invalid-example"}"#,
        )
        .await;
        tokio::time::timeout(Duration::from_millis(300), listener.accept())
            .await
            .is_err()
    });
    let form = phone("10000000000", "+86", true)
        .unwrap()
        .password("invalid-example")
        .unwrap();
    let error = submit(&base, form).await.unwrap_err();
    assert!(!error.to_string().contains("invalid-example"));
    assert!(server.await.unwrap());
}
