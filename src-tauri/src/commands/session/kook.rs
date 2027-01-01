use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;

use super::super::{
    AppState, VoiceSlot, VoiceState, begin_kook_login, commit_kook_login, lock, reset, stop_share,
    sync_denoise_auth,
};
use crate::diag::Operation;
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::auth::{self, QrStatus};
use crate::platform::Platform;
use crate::voice::VoiceSession;

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Restore {
    None,
    Ready { me: Value },
    Expired { message: String },
}

pub(super) async fn restore_session(state: &Mutex<AppState>) -> AppResult<Restore> {
    let Some(token) = auth::load_token()? else {
        return Ok(Restore::None);
    };
    let mut op = Operation::start("KOOK 恢复登录", "校验本地凭据并获取资料");
    let r = Api::new(Some(token.clone()))
        .inspect_err(|e| op.fail(e))?
        .me()
        .await;
    let mut s = lock(state).inspect_err(|e| op.fail(e))?;
    let superseded = s.token.as_deref().is_some_and(|t| t != token)
        || auth::load_token()?.as_deref() != Some(token.as_str());
    match r {
        _ if superseded => {
            op.finish("会话已切换，忽略旧响应");
            Ok(Restore::None)
        }
        Ok(me) => {
            let me =
                crate::kook::phone::profile(&me).map_err(|msg| AppError::Format(msg.into()))?;
            s.token = Some(token);
            s.gate.me = crate::kook::model::id_str(me.get("id"));
            if s.active_platform.is_none() {
                s.active_platform = Some(Platform::Kook);
            }
            sync_denoise_auth(&s);
            op.finish("登录已恢复");
            Ok(Restore::Ready { me })
        }
        Err(AppError::Unauthorized(message)) => {
            if s.token.is_none() {
                sync_denoise_auth(&s);
                op.step("清除过期凭据");
                auth::clear_token().inspect_err(|e| op.fail(e))?;
            }
            op.finish("凭据过期，等待重新登录");
            Ok(Restore::Expired { message })
        }
        Err(e) => op.complete(Err(e)),
    }
}

pub(super) async fn login_qr_code(state: &Mutex<AppState>) -> AppResult<String> {
    let generation = begin_kook_login(state)?;
    let api = Api::new(None)?;
    let content = auth::qr_code(&api).await?;
    {
        let mut s = lock(state)?;
        if s.kook_login_gen == generation && s.token.is_none() {
            s.kook_login_qr = Some(content.clone());
            return Ok(content);
        }
    }
    let _ = auth::qr_cancel(&api, &content).await;
    Err(AppError::Cancelled)
}

pub(super) async fn finish_qr_poll_with<F, Fut, S>(
    state: &Mutex<AppState>,
    generation: u64,
    status: QrStatus,
    token: Option<String>,
    mut fetch_me: F,
    save_token: S,
) -> AppResult<QrStatus>
where
    F: FnMut(String) -> Fut,
    Fut: Future<Output = AppResult<Value>>,
    S: FnOnce(&str) -> AppResult<()>,
{
    match (status, token) {
        (QrStatus::Confirmed { .. }, Some(token)) => {
            let mut op = Operation::start("KOOK 扫码确认", "获取个人资料");
            let me = match fetch_me(token.clone()).await {
                Ok(me) => me,
                Err(e @ AppError::Unauthorized(_)) => return op.complete(Err(e)),
                Err(e) => {
                    op.fail(&e);
                    op.step("重试获取个人资料");
                    fetch_me(token.clone()).await.inspect_err(|e| op.fail(e))?
                }
            };
            op.step("保存登录凭据");
            let me = commit_kook_login(state, generation, token, &me, save_token)
                .inspect_err(|e| op.fail(e))?;
            op.finish("登录完成");
            Ok(QrStatus::Confirmed { me: Some(me) })
        }
        (QrStatus::Confirmed { .. }, None) => Err(AppError::Format("登录响应缺少凭据".into())),
        (other, _) => Ok(other),
    }
}

pub(super) async fn login_qr_poll(content: String, state: &Mutex<AppState>) -> AppResult<QrStatus> {
    let generation = {
        let s = lock(state)?;
        if s.kook_login_qr.as_deref() != Some(content.as_str()) {
            return Err(AppError::Cancelled);
        }
        s.kook_login_gen
    };
    let (status, token) = auth::qr_poll(&Api::new(None)?, &content).await?;
    if matches!(status, QrStatus::Confirmed { .. }) {
        let mut s = lock(state)?;
        if s.kook_login_gen != generation || s.kook_login_qr.as_ref() != Some(&content) {
            return Err(AppError::Cancelled);
        }
        s.pending_qr_token = token;
    }
    Ok(status)
}

pub(super) async fn login_qr_confirm(content: &str, state: &Mutex<AppState>) -> AppResult<Value> {
    let (generation, token) = {
        let mut s = lock(state)?;
        if s.kook_login_qr.as_deref() != Some(content) {
            return Err(AppError::Cancelled);
        }
        (s.kook_login_gen, s.pending_qr_token.take())
    };
    let result = finish_qr_poll_with(
        state,
        generation,
        QrStatus::Confirmed { me: None },
        token,
        |tok| async move { Api::new(Some(tok))?.me().await },
        auth::save_token,
    )
    .await?;
    match result {
        QrStatus::Confirmed { me: Some(me) } => Ok(me),
        _ => Err(AppError::Cancelled),
    }
}

pub(super) fn take_platform_voice_on_logout(
    slot: &mut VoiceSlot,
    platform: Platform,
    all_logged_out: bool,
) -> Option<VoiceSession> {
    if all_logged_out {
        slot.reset_account();
    }
    let matched = slot
        .session
        .as_ref()
        .is_some_and(|sess| sess.platform == platform);
    if matched {
        slot.talk.set(false);
        slot.stop_test();
        slot.session.take()
    } else {
        if all_logged_out {
            slot.stop_test();
        }
        None
    }
}

pub(super) async fn logout(
    app: tauri::AppHandle,
    state: &Mutex<AppState>,
    voice: &VoiceState,
) -> AppResult<()> {
    let (all_logged_out, cleared) = crate::activity::clear_kook_on_logout(&app, || {
        let Ok(mut s) = lock(state) else {
            return (None, None, false, Err(AppError::Other("状态锁损坏".into())));
        };
        let token = s.token.clone();
        let session_id = s.session_id.clone();
        reset(&mut s);
        (
            token,
            session_id,
            s.token.is_none(),
            Ok((s.oopz.is_none(), auth::clear_token())),
        )
    })
    .await?;
    let old = {
        let mut slot = voice.0.lock().await;
        take_platform_voice_on_logout(&mut slot, Platform::Kook, all_logged_out)
    };
    if let Some(v) = old {
        tokio::join!(stop_share(&app), v.leave());
    }
    cleared
}
