import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../webviews/kookCaptcha.js", import.meta.url), "utf8");
const callback = "https://kook-verify.localhost/#ret=";

function page(provider: string, sdk: object) {
  const urls: string[] = [];
  const status = { textContent: "正在加载验证…" };
  const cancel = {} as { onclick(): void };
  const script = {} as { onload(): void };
  let watchdog: (() => void) | undefined;
  runInNewContext(source, {
    URLSearchParams,
    document: {
      documentElement: { dataset: { provider, instance: "fixture" } },
      querySelector: () => status,
      getElementById: () => cancel,
      createElement: () => script,
      head: { appendChild() {} },
    },
    window: { innerWidth: 420, addEventListener() {}, ...sdk },
    location: { replace: (url: string) => urls.push(url) },
    setTimeout(fn: () => void) { watchdog = fn; return 1; },
    clearTimeout() { watchdog = undefined; },
  });
  script.onload();
  return { urls, status, cancel, timeout: () => watchdog?.() };
}

function tencent() {
  let ready!: () => void;
  let done!: (result: unknown) => void;
  const p = page("tencent", {
    TencentCaptcha: class {
      constructor(_id: string, callback: typeof done, options: { ready(): void }) {
        ready = options.ready;
        done = callback;
      }
      show() {}
    },
  });
  return { ...p, ready, done };
}

test("腾讯验证在 SDK 确认就绪前保留加载超时，迟到的回调不再改变结果", () => {
  const p = tencent();
  expect(p.status.textContent).toBe("正在加载验证…");
  p.timeout();
  p.ready();
  p.cancel.onclick();
  expect(p.urls).toEqual([callback + "3"]);
  expect(p.status.textContent).toBe("正在加载验证…");
});

test("腾讯验证要求非空字符串凭据，成功后只回传一次", () => {
  const bad = tencent();
  bad.done({ ret: 0, ticket: "test", randstr: { invalid: true } });
  expect(bad.urls).toEqual([callback + "1"]);
  const p = tencent();
  p.ready();
  p.timeout();
  p.done({ ret: 0, ticket: "test", randstr: "a&b" });
  p.cancel.onclick();
  expect(p.urls).toEqual([callback + "0&ticket=test&randStr=a%26b"]);
});

function yidun() {
  let callbacks!: {
    onReady(): void;
    onError(): void;
    onVerify(error: Error | null, result?: { validate: string }): void;
    onClose(): void;
  };
  let init!: (widget: { verify(): void }) => void;
  const p = page("yidun", {
    initNECaptcha(options: typeof callbacks, loaded: typeof init) {
      callbacks = options;
      init = loaded;
    },
  });
  return { ...p, init, callbacks };
}

test("易盾异步打开失败和资源错误立即返回加载失败", () => {
  const broken = yidun();
  broken.init({ verify() { throw new Error("cannot open"); } });
  expect(broken.urls).toEqual([callback + "3"]);
  const p = yidun();
  p.init({ verify() {} });
  expect(p.status.textContent).toBe("正在加载验证…");
  p.callbacks.onError();
  expect(p.urls).toEqual([callback + "3"]);
});

test("易盾就绪后可重试，成功后关闭弹窗不会覆盖验证结果", () => {
  const p = yidun();
  p.init({ verify() {} });
  p.callbacks.onReady();
  p.timeout();
  expect(p.status.textContent).toBe("请完成下方验证");
  p.callbacks.onVerify(new Error("retry"));
  expect(p.urls).toEqual([]);
  p.callbacks.onVerify(null, { validate: "ticket+1" });
  p.callbacks.onClose();
  expect(p.urls).toEqual([callback + "0&ticket=ticket%2B1"]);
});

test("易盾未返回有效凭据时结束验证", () => {
  const p = yidun();
  p.init({ verify() {} });
  p.callbacks.onVerify(null, { validate: "" });
  expect(p.urls).toEqual([callback + "1"]);
});
