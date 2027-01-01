import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import Eye from "lucide-solid/icons/eye";
import EyeOff from "lucide-solid/icons/eye-off";
import { api, errorKind, errorText } from "../../lib/api";
import { accountGen, loginKookComplete, session } from "../../stores/session";
import QrLogin from "./QrLogin";

const methods = [
  ["qr", "扫码登录"], ["sms", "验证码登录"], ["password", "密码登录"],
] as const;
type Method = typeof methods[number][0];
let retryAt = 0;
const remaining = () => Math.max(0, Math.ceil((retryAt - Date.now()) / 1000));

export default function KookLogin(props: {
  onConfirming: (active: boolean) => void;
  onSuccess: () => void;
  confirming: () => boolean;
}) {
  const [method, setMethod] = createSignal<Method>("qr");
  const [number, setNumber] = createSignal("");
  const [editingNumber, setEditingNumber] = createSignal(false);
  const [prefix, setPrefix] = createSignal("86");
  const [code, setCode] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [visible, setVisible] = createSignal(false);
  const [agreed, setAgreed] = createSignal(false);
  const [error, setError] = createSignal("");
  const [seconds, setSeconds] = createSignal(remaining());
  const [busy, setBusy] = createSignal<"verify" | "submit" | null>(null);
  const sms = () => method() === "sms";
  const locked = () => !!busy() || props.confirming();
  let mounted = true;
  let policyRun = 0;
  let timer: number | undefined;
  let prefixInput: HTMLInputElement | undefined;
  let phoneInput: HTMLInputElement | undefined;
  let codeInput: HTMLInputElement | undefined;
  let sendButton: HTMLButtonElement | undefined;
  let passInput: HTMLInputElement | undefined;
  let consent: HTMLInputElement | undefined;

  function pending(state: ReturnType<typeof busy>) {
    setBusy(state);
    props.onConfirming(!!state);
  }
  function countdown() {
    window.clearTimeout(timer);
    setSeconds(remaining());
    if (seconds() > 0) timer = window.setTimeout(countdown, 1000);
  }
  onMount(countdown);
  onCleanup(() => {
    mounted = false;
    window.clearTimeout(timer);
    props.onConfirming(false);
    clearCredentials();
    setNumber("");
  });

  function clearCredentials() {
    setVisible(false);
    setPassword("");
    setCode("");
  }
  function choose(next: Method) {
    if (locked() || method() === next) return;
    policyRun++;
    setError("");
    clearCredentials();
    setMethod(next);
  }
  function navigate(e: KeyboardEvent, index: number) {
    if (locked()) return;
    const count = methods.length;
    const next = e.key === "ArrowRight" ? (index + 1) % count
      : e.key === "ArrowLeft" ? (index + count - 1) % count
      : e.key === "Home" ? 0 : e.key === "End" ? count - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    choose(methods[next][0]);
    document.getElementById("kook-tab-" + methods[next][0])?.focus();
  }
  function reject(message: string, input?: HTMLInputElement) {
    setError(message);
    input?.focus();
  }
  const validPrefix = () => /^[1-9]\d{0,2}$/.test(prefix());
  function localNumber(value: string) {
    const dial = "+" + prefix();
    return validPrefix() && /^\+\d+$/.test(value) && value.startsWith(dial) ? value.slice(dial.length) : value;
  }
  function phoneEdited() {
    clearCredentials();
    setError(localNumber(number()).startsWith("+") ? "请输入匹配的区号" : "");
  }
  async function request(sendCode: boolean) {
    if (method() === "qr" || locked() || (sendCode && (!sms() || remaining() > 0))) return;
    policyRun++;
    if (!validPrefix()) return reject("请输入正确的区号", prefixInput);
    const local = localNumber(number());
    if (local.startsWith("+")) return reject("请输入匹配的区号", prefixInput);
    const phonePattern = prefix() === "86" ? /^1\d{10}$/ : /^\d{5,15}$/;
    if (!phonePattern.test(local)) return reject("请输入正确的手机号", phoneInput);
    if (!sendCode && sms() && !/^\d{6}$/.test(code())) return reject("请输入 6 位短信验证码", codeInput);
    if (!sendCode && !sms() && Array.from(password()).length < 6) return reject("请输入至少 6 位的 KOOK 密码", passInput);
    if (!agreed()) return reject("请先阅读并同意 KOOK 用户协议与隐私政策", consent);
    const base = { number: local, countryCode: "+" + prefix(), agreed: agreed() };
    setError("");
    setVisible(false);
    pending(sendCode ? "verify" : "submit");
    try {
      if (sendCode) {
        await api.kookSendSms(base);
        retryAt = Date.now() + 60_000;
        if (mounted) {
          setCode("");
          countdown();
        }
        return;
      }
      const generation = accountGen();
      const me = sms()
        ? await api.kookLoginSms(base, code())
        : await api.kookLoginPassword(base, password());
      if (generation !== accountGen() || session.me) return;
      if (mounted) clearCredentials();
      if (await loginKookComplete(me)) {
        if (mounted) props.onSuccess();
      } else if (mounted) setError(session.notice ?? "KOOK 登录失败，请重试");
    } catch (e) {
      if (!mounted || (errorKind(e) === "local" && errorText(e) === "已取消")) return;
      setError(errorText(e));
    } finally {
      if (mounted) {
        pending(null);
        if (sendCode && sms()) (seconds() > 0 ? codeInput : sendButton)?.focus();
        else if (error()) (sms() ? codeInput : passInput)?.focus();
      }
    }
  }
  async function openPolicy(policy: "privacy" | "terms") {
    if (busy()) return;
    const run = ++policyRun;
    setError("");
    try { await api.kookOpenPolicy(policy); }
    catch { if (mounted && run === policyRun) setError("请前往 KOOK 官网查看用户协议和隐私政策"); }
  }
  return <div class="kook-login">
    <div class="sub-tabs" role="tablist" aria-label="KOOK 登录方式">
      <For each={methods}>{([id, label], index) =>
        <button id={"kook-tab-" + id} type="button" role="tab" class="sub-tab"
          aria-selected={method() === id} aria-controls="kook-panel"
          tabIndex={method() === id ? 0 : -1} onKeyDown={e => navigate(e, index())}
          disabled={locked()} onClick={() => choose(id)}>{label}</button>
      }</For>
    </div>
    <Show when={method() === "qr"}>
      <div id="kook-panel" role="tabpanel" aria-labelledby="kook-tab-qr">
        <QrLogin active={() => method() === "qr"} onConfirming={props.onConfirming} onSuccess={props.onSuccess} />
      </div>
    </Show>
    <Show when={method() !== "qr"}>
      <form id="kook-panel" role="tabpanel" aria-labelledby={"kook-tab-" + method()} class="kook-form"
        onSubmit={e => { e.preventDefault(); void request(false); }} noValidate>
        <label class="field-label" for="kook-phone">手机号</label>
        <div class="phone-group">
          <label class="prefix">+
            <input ref={prefixInput} type="tel" inputmode="numeric" aria-label="国家或地区区号" autocomplete="tel-country-code"
              value={prefix()} disabled={!!busy()} onFocus={e => e.currentTarget.select()}
              onInput={e => {
                const next = e.currentTarget.value.trim().replace(/^\+/, "");
                e.currentTarget.value = next;
                if (next === prefix()) return;
                setPrefix(next);
                phoneEdited();
              }} />
          </label>
          <input class="text-input" id="kook-phone" ref={phoneInput} type="tel" autocomplete="tel-national" inputmode="numeric"
            disabled={!!busy()} placeholder="请输入手机号" value={editingNumber() ? number() : localNumber(number())}
            onFocus={() => setEditingNumber(true)} onBlur={() => setEditingNumber(false)}
            onInput={e => {
              const value = e.currentTarget.value.trim().replace(/[()\s-]/g, "");
              e.currentTarget.value = editingNumber() ? value : localNumber(value);
              if (value === number()) return;
              setNumber(value);
              phoneEdited();
            }} />
        </div>
        <Show when={sms()} fallback={
          <>
            <label class="field-label" for="kook-password">密码</label>
            <div class="pw-wrap">
              <input class="text-input" id="kook-password" ref={passInput} type={visible() ? "text" : "password"}
                autocomplete="current-password" placeholder="请输入 KOOK 密码" disabled={!!busy()}
                value={password()} onInput={e => { setPassword(e.currentTarget.value); setError(""); }} />
              <button type="button" class="pw-toggle" aria-label={visible() ? "隐藏密码" : "显示密码"}
                disabled={!!busy()} aria-pressed={visible()} onClick={() => setVisible(v => !v)}>
                {visible() ? <EyeOff /> : <Eye />}
              </button>
            </div>
          </>
        }>
          <label class="field-label" for="kook-code">短信验证码</label>
          <div class="input-row">
            <input class="text-input" id="kook-code" ref={codeInput} type="text" inputmode="numeric"
              autocomplete="one-time-code" placeholder="6 位验证码" disabled={!!busy()} value={code()}
              onInput={e => { setCode(e.currentTarget.value = e.currentTarget.value.replace(/[\s-]/g, "")); setError(""); }} />
            <button ref={sendButton} class="code-btn" type="button" disabled={!!busy() || seconds() > 0} onClick={() => void request(true)}>
              {busy() === "verify" ? "验证中…" : seconds() > 0 ? seconds() + " 秒" : retryAt ? "重新获取" : "获取验证码"}
            </button>
          </div>
        </Show>
        <div class="kook-agreement">
          <label><input ref={consent} type="checkbox" checked={agreed()} disabled={!!busy()}
            onChange={e => { setAgreed(e.currentTarget.checked); setError(""); }} />我已阅读并同意</label>
          <button type="button" disabled={!!busy()} onClick={() => void openPolicy("terms")}>《用户协议》</button>
          和<button type="button" disabled={!!busy()} onClick={() => void openPolicy("privacy")}>《隐私政策》</button>
        </div>
        <p class="form-error" role="alert">{error()}</p>
        <button class="btn-primary full-btn" type="submit" disabled={!!busy()}>
          {busy() === "submit" ? "登录中…" : "登录"}
        </button>
      </form>
    </Show>
  </div>;
}
