use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::{AppHandle, State};

use super::{AppState, begin_kook_login, commit_kook_login, lock};
use crate::error::{AppError, AppResult};
use crate::kook::{
    BASE, CLIENT_VERSION,
    api::Api,
    auth,
    captcha::Challenge,
    phone::{Form, Phone},
};

#[derive(Default)]
pub struct PhoneLogin(tokio::sync::Mutex<Option<Instant>>);

#[cfg(test)]
mod tests;

impl PhoneLogin {
    fn acquire(&self, sending: bool) -> AppResult<tokio::sync::MutexGuard<'_, Option<Instant>>> {
        let guard = self.0.try_lock().map_err(|_| message("登录请求正在进行"))?;
        if sending && guard.is_some_and(|sent| sent.elapsed() < Duration::from_secs(60)) {
            return Err(message("验证码已发送，请稍后再试"));
        }
        Ok(guard)
    }
}

fn message(text: &'static str) -> AppError {
    AppError::Other(text.to_owned())
}

fn phone<'a>(number: &'a str, country: &'a str, agreed: bool) -> AppResult<Phone<'a>> {
    if !agreed {
        return Err(message("请先阅读并同意 KOOK 用户协议与隐私政策"));
    }
    Phone::new(number, country).map_err(message)
}

fn check_current(state: &Mutex<AppState>, generation: u64) -> AppResult<()> {
    let s = lock(state)?;
    if s.kook_login_gen != generation || s.token.is_some() {
        return Err(AppError::Cancelled);
    }
    Ok(())
}

async fn submit(origin: &str, form: Form) -> AppResult<Option<String>> {
    let client = reqwest::Client::builder().user_agent(crate::kook::USER_AGENT);
    let client = client
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| message("无法初始化 KOOK 连接"))?;
    let res = client
        .post(format!("{origin}{}", form.path))
        .header("Accept-Language", "zh-CN")
        .header("Accept", "application/json")
        .header("x-client-version", CLIENT_VERSION)
        .json(&form.body)
        .send()
        .await
        .map_err(|_| message("无法连接 KOOK，请检查网络后重试"))?;
    let status = res.status().as_u16();
    let bytes = res
        .bytes()
        .await
        .map_err(|_| message("未收到完整的 KOOK 响应"))?;
    form.response(status, &bytes).map_err(message)
}

#[tauri::command]
pub async fn kook_send_sms(
    number: String,
    country_code: String,
    agreed: bool,
    app: AppHandle,
    login: State<'_, PhoneLogin>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let phone = phone(&number, &country_code, agreed)?;
    let mut last = login.acquire(true)?;
    let generation = begin_kook_login(&state)?;
    let settings = Api::new(None)?
        .get("/api/v3/user/settings", &[] as &[(&str, &str)])
        .await
        .map_err(|_| message("无法获取 KOOK 验证配置，请检查网络或改用密码登录"))?;
    let challenge = Challenge::from_settings(&settings).map_err(message)?;
    check_current(&state, generation)?;
    let response = crate::kook::captcha_window::show(&app, &challenge).await?;
    let proof = challenge
        .result(&response)
        .map_err(message)?
        .ok_or(AppError::Cancelled)?;
    check_current(&state, generation)?;
    submit(BASE, phone.request_code(proof)).await?;
    *last = Some(Instant::now());
    Ok(())
}

async fn sign_in(form: Form, login: &PhoneLogin, state: &Mutex<AppState>) -> AppResult<Value> {
    sign_in_with(form, login, state, BASE, &Api::new(None)?, auth::save_token).await
}

async fn sign_in_with(
    form: Form,
    login: &PhoneLogin,
    state: &Mutex<AppState>,
    origin: &str,
    api: &Api,
    save: impl FnOnce(&str) -> AppResult<()>,
) -> AppResult<Value> {
    let _guard = login.acquire(false)?;
    let generation = begin_kook_login(state)?;
    let token = submit(origin, form)
        .await?
        .ok_or_else(|| message("KOOK 未确认登录"))?;
    check_current(state, generation)?;
    let me = api
        .with_token(Some(token.clone()))
        .me()
        .await
        .map_err(|_| message("无法确认 KOOK 账号，请检查网络后重新登录"))?;
    commit_kook_login(state, generation, token, &me, save)
}

#[tauri::command]
pub async fn kook_login_sms(
    number: String,
    country_code: String,
    code: String,
    agreed: bool,
    login: State<'_, PhoneLogin>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    let form = phone(&number, &country_code, agreed)?
        .sms(&code)
        .map_err(message)?;
    sign_in(form, &login, &state).await
}

#[tauri::command]
pub async fn kook_login_password(
    number: String,
    country_code: String,
    password: String,
    agreed: bool,
    login: State<'_, PhoneLogin>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Value> {
    let form = phone(&number, &country_code, agreed)?
        .password(&password)
        .map_err(message)?;
    sign_in(form, &login, &state).await
}

#[tauri::command]
pub async fn kook_open_policy(app: AppHandle, policy: String) -> AppResult<()> {
    if !matches!(policy.as_str(), "privacy" | "terms") {
        return Err(message("未知的协议"));
    }
    {
        use tauri_plugin_opener::OpenerExt;
        let page = if policy == "terms" {
            "protocol"
        } else {
            "privacy"
        };
        app.opener()
            .open_url(format!("{BASE}/{page}.html?external=true"), None::<&str>)
            .map_err(|_| message("无法打开浏览器，请在 KOOK 官网查看协议"))?;
    }
    Ok(())
}
