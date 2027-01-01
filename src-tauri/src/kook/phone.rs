use serde_json::{Value, json};

pub type FormResult<T> = Result<T, &'static str>;

pub struct Phone<'a> {
    number: &'a str,
    prefix: &'a str,
}

impl<'a> Phone<'a> {
    pub fn new(number: &'a str, country: &'a str) -> FormResult<Self> {
        let prefix = country.trim().strip_prefix('+').ok_or("请选择国家或地区")?;
        let number = number.trim();
        if !(1..=3).contains(&prefix.len())
            || prefix.starts_with('0')
            || !prefix.bytes().all(|c| c.is_ascii_digit())
        {
            return Err("请选择正确的区号");
        }
        if !number.bytes().all(|c| c.is_ascii_digit())
            || !(5..=15).contains(&number.len())
            || (prefix == "86" && (number.len() != 11 || !number.starts_with('1')))
        {
            return Err("请输入正确的手机号");
        }
        Ok(Self { number, prefix })
    }

    pub fn request_code(&self, proof: Value) -> Form {
        let mut body = json!({
            "mobile": self.number, "mobile_prefix": self.prefix, "type": "login",
        });
        body["sign2"] = proof;
        Form {
            path: "/api/v2/auth/phone-verification",
            body,
        }
    }

    pub fn password(&self, password: &str) -> FormResult<Form> {
        if password.chars().count() < 6 {
            return Err("请输入至少 6 位的 KOOK 密码");
        }
        Ok(Form {
            path: "/api/v2/auth/login",
            body: json!({
                "mobile": self.number, "mobile_prefix": self.prefix,
                "password": password, "remember": true,
            }),
        })
    }

    pub fn sms(&self, code: &str) -> FormResult<Form> {
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|c| c.is_ascii_digit()) {
            return Err("请输入 6 位短信验证码");
        }
        Ok(Form {
            path: "/api/v2/auth/verify-code-login",
            body: json!({
                "mobile": self.number, "mobile_prefix": self.prefix,
                "code": code, "remember": true,
            }),
        })
    }
}

pub struct Form {
    pub path: &'static str,
    pub body: Value,
}

impl Form {
    pub fn response(&self, status: u16, bytes: &[u8]) -> FormResult<Option<String>> {
        let sending = self.body.get("sign2").is_some();
        if status == 429 {
            return Err("请求过于频繁，请稍后再试");
        }
        if status >= 500 {
            return Err("KOOK 服务暂时不可用，请稍后重试");
        }
        let verification_error = if sending {
            "KOOK 未通过安全验证，请重试或改用密码登录"
        } else {
            "KOOK 要求进一步验证，请使用其他登录方式"
        };
        if status == 403 {
            return Err(verification_error);
        }
        if sending && bytes.is_empty() && (200..300).contains(&status) {
            return Ok(None);
        }
        let invalid_response = "KOOK 响应异常，请稍后再试";
        let body: Value = serde_json::from_slice(bytes).map_err(|_| invalid_response)?;
        if ["sign", "sign2", "captcha"]
            .iter()
            .any(|key| body["message"].get(*key).is_some())
        {
            return Err(verification_error);
        }
        let code = match body.get("code") {
            None => 0,
            Some(value) => value
                .as_i64()
                .or_else(|| value.as_str()?.parse().ok())
                .ok_or(invalid_response)?,
        };
        let invalid = !(200..300).contains(&status)
            || code != 0
            || body
                .get("error")
                .is_some_and(|v| !v.is_null() && v != false)
            || body.get("success").is_some_and(|v| v != true)
            || (sending && body.get("code").is_none() && body["success"] != true);
        if invalid {
            if code == 429 {
                return Err("请求过于频繁，请稍后再试");
            }
            if sending {
                return Err("KOOK 未发送验证码，请检查号码或稍后再试");
            }
            return Err(if self.body.get("password").is_some() {
                "手机号或密码错误，或账号需要验证。请尝试短信登录"
            } else {
                "手机号或验证码有误，或验证码已失效"
            });
        }
        if sending {
            return Ok(None);
        }
        let token = body
            .get("token")
            .or_else(|| body["data"].get("token"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty() && value.bytes().all(|c| c.is_ascii_graphic()))
            .ok_or("KOOK 尚未完成登录，请完成账号验证或切换登录方式")?;
        Ok(Some(token.to_owned()))
    }
}

pub fn profile(me: &Value) -> FormResult<Value> {
    let id = match &me["id"] {
        Value::String(s) if !s.is_empty() && s.trim() == s && s != "0" => s.clone(),
        Value::Number(n) if n.as_u64().is_some_and(|id| id > 0) => n.to_string(),
        _ => return Err("KOOK 账号信息不完整"),
    };
    let mut user = json!({ "id": id });
    for field in ["username", "nickname", "avatar", "identify_num"] {
        if let Some(value) = me[field].as_str() {
            user[field] = Value::String(value.to_owned());
        }
    }
    if let Some(tag) = me["identify_num"].as_u64() {
        user["identify_num"] = Value::String(tag.to_string());
    }
    Ok(user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_preserve_leading_zeros_and_keep_secrets_separate() {
        let phone = Phone::new("10000000000", "+86").unwrap();
        let sms = phone.sms("004567").unwrap();
        assert_eq!(
            sms.body,
            json!({"mobile":"10000000000","mobile_prefix":"86","code":"004567","remember":true})
        );
        assert!(sms.path.ends_with("/verify-code-login"));
        let pass = phone.password("  test  ").unwrap();
        assert_eq!(pass.body["password"], "  test  ");
        assert!(pass.body.get("code").is_none());
        assert!(pass.path.ends_with("/auth/login"));
        let request = phone.request_code(json!({"ticket":"fixture"}));
        assert_eq!(request.body["type"], "login");
        assert_eq!(request.body["sign2"]["ticket"], "fixture");
        assert!(request.body.get("password").is_none());
        assert!(request.response(204, b"").unwrap().is_none());
        assert!(request.response(429, b"").is_err());
        assert!(request.response(200, br#"{"code":1}"#).is_err());
    }

    #[test]
    fn malformed_status_codes_do_not_start_a_cooldown_or_accept_a_token() {
        let phone = Phone::new("10000000000", "+86").unwrap();
        let request = phone.request_code(json!({"ticket":"fixture"}));
        let login = phone.sms("001234").unwrap();
        for code in [json!("INVALID_CAPTCHA"), json!(false), Value::Null] {
            let body = json!({"code":code, "token":"fixture"}).to_string();
            assert!(request.response(200, body.as_bytes()).is_err());
            assert!(login.response(200, body.as_bytes()).is_err());
        }
        assert_eq!(request.response(200, br#"{"code":"0"}"#), Ok(None));
    }

    #[test]
    fn sending_requires_explicit_success_and_preserves_verification_errors() {
        let request = Phone::new("10000000000", "+86")
            .unwrap()
            .request_code(json!({}));
        for body in [
            "null",
            "[]",
            "{}",
            "true",
            r#"{"message":"failed"}"#,
            r#"{"code":0,"success":false}"#,
        ] {
            assert!(request.response(200, body.as_bytes()).is_err(), "{body}");
        }
        for (status, body) in [
            (403, ""),
            (403, r#"{"code":"INVALID_CAPTCHA"}"#),
            (200, r#"{"message":{"sign2":["invalid"]}}"#),
            (
                422,
                r#"{"code":"INVALID_CAPTCHA","message":{"captcha":["invalid"]}}"#,
            ),
        ] {
            assert!(
                request
                    .response(status, body.as_bytes())
                    .unwrap_err()
                    .contains("安全验证")
            );
        }
        assert_eq!(request.response(200, br#"{"success":true}"#), Ok(None));
    }

    #[test]
    fn profile_rejects_invalid_ids() {
        for id in [json!(0), json!("0"), json!(" "), json!(-1), json!(1.5)] {
            assert!(profile(&json!({"id": id})).is_err());
        }
    }

    #[test]
    fn bad_inputs_do_not_create_requests() {
        for (n, c) in [
            ("100", "+86"),
            ("10000000000", "+86?"),
            ("a23456", "+1"),
            ("20000000000", "+86"),
        ] {
            assert!(Phone::new(n, c).is_err());
        }
        let p = Phone::new("98765432", "+852").unwrap();
        assert_eq!(p.prefix, "852");
        assert!(p.password("a").is_err());
        assert!(p.sms("1 2345").is_err());
        assert!(p.sms("12345").is_err());
    }

    #[test]
    fn requires_valid_success_and_never_displays_credential_responses() {
        let form = Phone::new("10000000000", "+86")
            .unwrap()
            .sms("004567")
            .unwrap();
        for body in [
            br#"{"token":"fixture"}"#.as_slice(),
            br#"{"code":0,"data":{"token":"fixture"}}"#,
        ] {
            assert_eq!(
                form.response(200, body).unwrap().as_deref(),
                Some("fixture")
            );
        }
        for (status, body) in [
            (401, r#"{"message":"fixture","token":"fixture"}"#),
            (422, r#"{"message":{"sign":["fixture"]}}"#),
            (200, r#"{"token":"","user":{"id":1}}"#),
            (200, r#"{"code":123,"token":"fixture"}"#),
            (200, r#"{"token":"fixture\n"}"#),
            (200, "fixture"),
        ] {
            assert!(
                !form
                    .response(status, body.as_bytes())
                    .unwrap_err()
                    .contains("fixture")
            );
        }
        assert!(profile(&json!({ "username": "x" })).is_err());
        let rich = profile(
            &json!({"id":9_007_199_254_740_993_u64,"mobile":"private","avatar":false,"identify_num":4}),
        )
        .unwrap();
        assert_eq!(rich, json!({"id":"9007199254740993","identify_num":"4"}));
        assert_eq!(
            profile(&json!({ "id":"abc","username":"u","token":"secret","mobile":"private" }))
                .unwrap(),
            json!({ "id":"abc","username":"u" })
        );
    }
}
