import { expect, mock } from "bun:test";
import { createSignal, type JSX } from "solid-js";
import { render } from "solid-js/web";
import {
  auto,
  calls,
  hold,
  installSessionMocks,
  pending,
  release,
  settle,
} from "../../../../stores/__tests__/helpers/sessionFixture";

installSessionMocks();
mock.module("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => "light",
    onThemeChanged: async () => () => {},
    isFullscreen: async () => false,
    isMaximized: async () => false,
    onResized: async () => () => {},
  }),
}));

const origSetTimeout = globalThis.setTimeout;
globalThis.setTimeout = ((fn: TimerHandler, ms?: number, ...rest: unknown[]) =>
  origSetTimeout(fn, ms && ms >= 1000 ? 0 : ms, ...rest)) as typeof setTimeout;

const { session, setSession } = await import("../../../../stores/session");
const { setShare } = await import("../../../../stores/share");
const { setVoice } = await import("../../../../stores/voice");
const { setWatch } = await import("../../../../stores/watch");
const { default: QrLogin } = await import("../../QrLogin");
const { default: ScreenViewers } = await import("../../../layout/ScreenViewers");

function mount(fn: () => JSX.Element) {
  const host = document.createElement("div");
  document.body.append(host);
  const dispose = render(fn, host);
  return {
    host,
    cleanup() {
      dispose();
      host.remove();
    },
  };
}

async function waitPending(cmd: string) {
  for (let i = 0; i < 40; i++) {
    if (pending.some((p) => p.cmd === cmd)) return;
    await settle();
  }
  throw new Error(`timeout waiting for ${cmd}`);
}

export async function runQrLoginDomSuite() {
  setSession({ phase: "login", me: null, oopz: null, notice: null, error: null });
  hold.clear();
  pending.length = 0;
  hold.add("login_qr_code");
  hold.add("login_qr_poll");
  hold.add("login_qr_confirm");

  const [active, setActive] = createSignal(true);
  const confirmingLog: boolean[] = [];
  let successCount = 0;

  const qrView = mount(() => (
    <QrLogin
      active={active}
      onConfirming={(busy) => confirmingLog.push(busy)}
      onSuccess={() => {
        successCount += 1;
      }}
    />
  ));
  await waitPending("login_qr_code");

  const pane = qrView.host.querySelector(".qr-pane")!;
  expect(pane.querySelector(".qr-hint-slot")?.getAttribute("aria-hidden")).toBe("true");
  expect(pane.querySelector(":scope > p.status-text")).toBeNull();
  expect(pane.querySelector(".error-text")).toBeNull();
  expect(pane.querySelector(".qr-retry")).toBeNull();
  expect(pane.querySelector(".qr-overlay .status-text")?.textContent).toBe("正在获取二维码");

  release("login_qr_code", "kook-qr-token-1");
  await waitPending("login_qr_poll");

  expect(pane.querySelector(".qr-hint-slot")).toBeNull();
  expect(pane.querySelector(".qr-overlay")).toBeNull();
  expect(pane.querySelector(":scope > p.status-text")?.getAttribute("role")).toBe("status");
  expect(pane.querySelector(":scope > p.status-text")?.textContent).toBe("使用 KOOK 手机端扫码登录");
  expect(pane.querySelector(".qr-retry")).toBeNull();

  release("login_qr_poll", { status: "scanned" });
  await waitPending("login_qr_poll");

  expect(pane.querySelector(".qr-hint-slot")).toBeNull();
  expect(pane.querySelector(":scope > p.status-text.ok")?.getAttribute("role")).toBe("status");
  expect(pane.querySelector(":scope > p.status-text.ok")?.textContent).toBe("在手机上确认登录");
  expect(pane.querySelector(".qr-retry")).toBeNull();

  hold.delete("login_qr_poll");
  auto.login_qr_poll = () => {
    hold.add("login_qr_poll");
    delete auto.login_qr_poll;
    throw { kind: "network", message: "瞬断" };
  };
  release("login_qr_poll", { status: "scanned" });
  await waitPending("login_qr_poll");
  expect(pane.querySelector(".qr-hint-slot")).toBeNull();
  expect(pane.querySelector(":scope > p.status-text.ok")?.textContent).toBe("在手机上确认登录");
  expect(pane.querySelector(".error-text")?.textContent).toContain("查询扫码状态失败");
  expect(pane.querySelector(".qr-retry")).not.toBeNull();

  release("login_qr_poll", { status: "confirmed" });
  await waitPending("login_qr_confirm");

  expect(pane.querySelector(".qr-hint-slot")?.getAttribute("aria-hidden")).toBe("true");
  expect(pane.querySelector(":scope > p.status-text")).toBeNull();
  expect(pane.querySelector(".error-text")).toBeNull();
  expect(pane.querySelector(".qr-retry")).toBeNull();
  expect(pane.querySelector(".qr-overlay .status-text")?.textContent).toBe("登录中");
  expect(confirmingLog).toContain(true);

  release("login_qr_confirm", { id: "u-me", username: "扫码用户", identify_num: "1001", avatar: "" });
  await settle();
  expect(successCount).toBe(1);
  expect(confirmingLog[confirmingLog.length - 1]).toBe(false);

  setActive(false);
  await settle();
  setSession({ phase: "login", me: null, notice: null });
  hold.delete("login_qr_code");
  auto.login_qr_code = () => "kook-qr-token-2";
  setActive(true);
  await waitPending("login_qr_poll");

  release("login_qr_poll", { status: "unknown" });
  await settle();
  expect(pane.querySelector(".qr-hint-slot")).toBeNull();
  expect(pane.querySelector(":scope > p.status-text")).toBeNull();
  expect(pane.querySelector(".qr-retry")?.textContent?.trim()).toBe("刷新二维码");

  auto.login_qr_code = () => {
    throw { kind: "network", message: "连接超时" };
  };
  pane.querySelector<HTMLButtonElement>(".qr-retry")!.click();
  await settle();
  expect(pane.querySelector(".qr-hint-slot")).toBeNull();
  expect(pane.querySelector(":scope > p.status-text")).toBeNull();
  expect(pane.querySelector(".error-text")?.getAttribute("role")).toBe("alert");
  expect(pane.querySelector(".qr-retry")).not.toBeNull();

  auto.login_qr_code = () => "stale-confirm";
  pane.querySelector<HTMLButtonElement>(".qr-retry")!.click();
  await waitPending("login_qr_poll");
  release("login_qr_poll", { status: "confirmed" });
  await waitPending("login_qr_confirm");
  setActive(false);
  release("login_qr_confirm", { id: "stale" });
  await settle();
  expect(session.me).toBeNull();
  expect(successCount).toBe(1);
  expect(confirmingLog[confirmingLog.length - 1]).toBe(false);
  expect(calls.filter(c => c.cmd === "login_qr_cancel").map(c => c.args.content)).toEqual([
    "kook-qr-token-2", "stale-confirm",
  ]);

  auto.login_qr_code = () => "committed-confirm";
  setActive(true);
  await waitPending("login_qr_poll");
  release("login_qr_poll", { status: "confirmed" });
  await waitPending("login_qr_confirm");
  qrView.cleanup();
  release("login_qr_confirm", { id: "committed" });
  await settle();
  expect(session.me?.id).toBe("committed");
  expect(successCount).toBe(1);
  setSession("me", null);
  hold.clear();
  pending.length = 0;

  setVoice({
    phase: "connected",
    channelId: "vc-1",
    me: {
      id: "u-host",
      name: "主播",
      avatar: "",
      device: "pc",
      micOff: false,
      headsetOff: false,
      permissionSay: true,
      serverMute: false,
    },
  });
  setShare({
    phase: "live",
    watchable: true,
    channelId: "vc-1",
    viewers: [
      { id: "v-1", name: "观众甲", avatar: "" },
      { id: "v-2", name: "观众乙", avatar: "" },
    ],
    viewerLimit: 20,
  });
  setWatch({
    phase: "playing",
    generation: 1,
    userId: "u-host",
    channelId: "vc-1",
    mode: "stage",
  });
  let barRef: HTMLDivElement | undefined;
  const svView = mount(() => (
    <div ref={barRef}>
      <ScreenViewers bar={() => barRef} onOpen={() => {}} />
    </div>
  ));
  await settle();
  svView.host.querySelector<HTMLButtonElement>(".screen-viewer-btn")!.click();
  await settle();

  const pop = document.querySelector(".screen-viewer-pop")!;
  expect({ step: "pop", ok: Boolean(pop) }).toEqual({ step: "pop", ok: true });
  const box = pop.querySelector(".screen-viewer-box")!;
  expect({ step: "box", ok: box?.parentElement === pop }).toEqual({ step: "box", ok: true });
  const list = box.querySelector<HTMLDivElement>(".screen-viewer-list")!;
  expect({ step: "list", ok: list?.parentElement === box }).toEqual({ step: "list", ok: true });
  expect(list.getAttribute("tabindex")).toBe("0");
  expect(list.querySelectorAll(".screen-viewer-row").length).toBe(2);
  expect({ step: "focus", activeClass: document.activeElement?.className }).toEqual({
    step: "focus",
    activeClass: "screen-viewer-list",
  });

  setShare("viewers", []);
  await settle();
  expect(pop.querySelector(".screen-viewer-box")).toBeNull();
  expect(pop.querySelector(".screen-viewer-empty")?.textContent).toBe("暂无观众");

  svView.cleanup();
}
