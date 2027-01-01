use serde_json::{Value, json};
use url::Url;

pub(crate) const CALLBACK: &str = "kook-verify.localhost";
const UNSUPPORTED: &str = "暂时无法加载 KOOK 人机验证，请稍后重试或改用密码登录";
const INVALID: &str = "KOOK 人机验证未完成，请重试";
const YIDUN_DNS: &str = "*.nstool.netease.com";
const YIDUN: &[&str] = &[
    "cstaticdun.126.net",
    "cstaticdun1.126.net",
    "cstaticdun-v6.126.net",
    "c.dun.163.com",
    "c.dun.163yun.com",
    "c-v6.dun.163.com",
    "ac.dun.163.com",
    "ac.dun.163yun.com",
    "ac-v6.dun.163yun.com",
    "da.dun.163.com",
    "ir-sdk.dun.163.com",
    "ir-sdk.dun.163yun.com",
    YIDUN_DNS,
    "necaptcha.nosdn.127.net",
];
const TENCENT: &[&str] = &[
    "turing.captcha.qcloud.com",
    "turing.captcha.gtimg.com",
    "captcha.gtimg.com",
    "ssl.captcha.qq.com",
];

pub(super) struct Resources {
    pub html: String,
    pub policy: String,
}

pub(crate) struct Challenge {
    provider: &'static str,
    instance: String,
}

impl Challenge {
    pub fn from_settings(settings: &Value) -> Result<Self, &'static str> {
        let (provider, id) = match settings.get("sms_captcha").filter(|v| !v.is_null()) {
            Some(sms) => {
                if sms.get("enable") == Some(&Value::Bool(false)) {
                    return Err(UNSUPPORTED);
                }
                let provider = match sms["provider"].as_str() {
                    Some("yidun") => "yidun",
                    Some("tencent") => "tencent",
                    _ => return Err(UNSUPPORTED),
                };
                (provider, &sms["params"]["instance"])
            }
            None => (
                "tencent",
                settings
                    .get("default_captcha_instance")
                    .filter(|id| !id.is_null())
                    .unwrap_or(&settings["captcha_instance"]),
            ),
        };
        let instance = match id {
            Value::String(s) => s.clone(),
            Value::Number(n) if n.is_u64() => n.to_string(),
            _ => return Err(UNSUPPORTED),
        };
        if !(1..=128).contains(&instance.len())
            || !instance
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(UNSUPPORTED);
        }
        Ok(Self { provider, instance })
    }

    fn hosts(&self) -> &'static [&'static str] {
        if self.provider == "yidun" {
            YIDUN
        } else {
            TENCENT
        }
    }

    pub(super) fn resources(&self, dark: bool) -> Resources {
        let hosts = self.hosts();
        let origins = hosts
            .iter()
            .filter(|host| !host.starts_with("*."))
            .map(|host| format!("https://{host}"))
            .collect::<Vec<_>>()
            .join(" ");
        let scripts = hosts
            .iter()
            .filter(|host| !host.starts_with("ir-sdk.") && !host.starts_with("necaptcha."))
            .map(|&host| match host {
                YIDUN_DNS => format!("https://{host}/ip.js"),
                _ => format!("https://{host}"),
            })
            .collect::<Vec<_>>()
            .join(" ");
        let eval = if self.provider == "yidun" {
            "'unsafe-eval'"
        } else {
            ""
        };
        let policy = format!(
            "default-src 'none'; script-src 'self' {eval} {scripts}; \
             style-src 'self' 'unsafe-inline' {origins}; img-src 'self' data: blob: {origins}; \
             font-src data: {origins}; media-src blob: {origins}; frame-src {origins}; \
             connect-src {origins}; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
        );
        let theme = if dark { "dark" } else { "light" };
        let html = format!(
            r#"<!DOCTYPE html><html lang="zh-CN" data-theme="{theme}" data-provider="{}" data-instance="{}">
<head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>KOOK 安全验证</title><link rel="stylesheet" href="/captcha.css"><script defer src="/captcha.js"></script></head>
<body><main><h1>KOOK 安全验证</h1><p role="status">正在加载验证…</p>
<button type="button" id="cancel">取消</button></main></body></html>"#,
            self.provider, self.instance
        );
        Resources { html, policy }
    }

    pub fn result(&self, url: &Url) -> Result<Option<Value>, &'static str> {
        if url.scheme() != "https"
            || url.host_str() != Some(CALLBACK)
            || url.path() != "/"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
        {
            return Err(INVALID);
        }
        let fragment = url.fragment().ok_or(INVALID)?;
        let field = |key: &str| {
            let mut values =
                url::form_urlencoded::parse(fragment.as_bytes()).filter(|(k, _)| k == key);
            let (_, value) = values.next()?;
            values.next().is_none().then(|| value.into_owned())
        };
        match field("ret").as_deref() {
            Some("2") => return Ok(None),
            Some("0") => {}
            Some("3") => return Err(UNSUPPORTED),
            _ => return Err(INVALID),
        }
        let valid =
            |s: &String| !s.is_empty() && !s.chars().any(|c| c.is_control() || c.is_whitespace());
        let ticket = field("ticket")
            .filter(valid)
            .filter(|s| !s.starts_with("terror_1001_") && !s.starts_with("trerror_1001_"))
            .ok_or(INVALID)?;
        let mut proof = json!({"provider":self.provider,"instance":self.instance,"ticket":ticket});
        if self.provider == "tencent" {
            proof["rand_str"] = Value::String(field("randStr").filter(valid).ok_or(INVALID)?);
        }
        Ok(Some(proof))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_unknown_and_unsafe_provider_configuration() {
        for config in [
            json!({}),
            json!({"sms_captcha":{"provider":"other","params":{"instance":"abc"}}}),
            json!({"captcha_instance":"\"<script>"}),
            json!({"sms_captcha":{"enable":false,"provider":"yidun","params":{"instance":"abc"}}}),
        ] {
            assert!(Challenge::from_settings(&config).is_err());
        }
    }

    #[test]
    fn yidun_dns_probe_can_only_load_its_script() {
        let page = Challenge::from_settings(&json!({
            "sms_captcha":{"provider":"yidun","params":{"instance":"abc"}}
        }))
        .unwrap()
        .resources(false);
        let policy = &page.policy;
        let scripts = policy
            .split(';')
            .map(str::trim)
            .find(|rule| rule.starts_with("script-src "))
            .unwrap();
        assert_eq!(policy.matches("*.").count(), 1);
        assert!(
            scripts
                .split_whitespace()
                .any(|src| src == "https://*.nstool.netease.com/ip.js")
        );
        assert!(!scripts.contains("ir-sdk."));
        assert!(!scripts.contains("necaptcha."));
        assert!(!scripts.contains("unsafe-inline"));
    }

    #[test]
    fn provider_controls_ticket_shape_and_origin_policy() {
        let yidun = Challenge::from_settings(&json!({
            "sms_captcha":{"provider":"yidun","params":{"instance":"abc"}},
            "default_captcha_instance":456
        }))
        .unwrap();
        let tencent = Challenge::from_settings(&json!({"default_captcha_instance":456})).unwrap();
        let page = yidun.resources(false);
        assert!(page.html.contains("data-provider=\"yidun\""));
        assert!(page.policy.contains("'unsafe-eval'"));
        assert!(!tencent.resources(true).policy.contains("unsafe-eval"));
        assert!(!page.policy.contains("https://*.163.com"));
        let url = |s: &str| Url::parse(&format!("https://{CALLBACK}/#{s}")).unwrap();
        assert_eq!(yidun.result(&url("ret=2")), Ok(None));
        assert!(yidun.result(&url("ret=0")).is_err());
        assert!(yidun.result(&url("ret=1")).is_err());
        assert!(yidun.result(&url("ret=0&ticket=a&ticket=b")).is_err());
        assert!(yidun.result(&url("ret=0&ret=2&ticket=a")).is_err());
        assert!(
            yidun
                .result(&Url::parse("https://kook-verify.localhost/?ret=0&ticket=a").unwrap())
                .is_err()
        );
        assert!(
            yidun
                .result(&Url::parse("https://other.invalid/#ret=2").unwrap())
                .is_err()
        );
        assert_eq!(
            yidun
                .result(&url("ret=0&ticket=fixture%2B1"))
                .unwrap()
                .unwrap(),
            json!({"provider":"yidun","ticket":"fixture+1","instance":"abc"})
        );
        assert!(tencent.result(&url("ret=0&ticket=fixture")).is_err());
        for invalid in ["terror_1001_test", "trerror_1001_test", "%20", "%0a"] {
            assert!(
                tencent
                    .result(&url(&format!("ret=0&ticket={invalid}&randStr=test")))
                    .is_err()
            );
        }
        assert_eq!(
            tencent
                .result(&url("ret=0&ticket=fixture&randStr=test"))
                .unwrap()
                .unwrap()["rand_str"],
            "test"
        );
    }
}
