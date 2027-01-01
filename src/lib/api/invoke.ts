import { invoke as tauriInvoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import { logInfo, logOnce, logUiAnomaly, logWarn } from "../diag";

export type Raw = Record<string, any>;
export type Platform = "kook" | "oopz";
export type ErrorKind = "not_sent" | "rejected" | "uncertain" | "local" | "unauthorized" | "rate_limited";

const KINDS: ErrorKind[] = ["not_sent", "rejected", "uncertain", "local", "unauthorized", "rate_limited"];

let onUnauthorized: (message: string, gen: number) => void = () => {};
let generation: () => number = () => 0;
export const setUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onUnauthorized = f;
  generation = gen;
};

let onOopzUnauthorized: (message: string, gen: number) => void = () => {};
let oopzGeneration: () => number = () => 0;
export const setOopzUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onOopzUnauthorized = f;
  oopzGeneration = gen;
};

function appError(e: unknown): { kind: ErrorKind; message: string } | null {
  let value = e;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (!value || typeof value !== "object") return null;
  const { kind, message } = value as Raw;
  return KINDS.includes(kind) && typeof message === "string" ? { kind, message } : null;
}

export function errorText(e: unknown): string {
  const app = appError(e);
  if (app) return app.message;
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && typeof (e as Raw).message === "string") return (e as Raw).message;
  return "未知错误";
}

export function errorKind(e: unknown): ErrorKind {
  return appError(e)?.kind ?? "uncertain";
}

export function withOptional(base: Record<string, unknown>, extra?: Record<string, unknown>): InvokeArgs {
  if (!extra) return base;
  const out: Record<string, unknown> = { ...base };
  let changed = false;
  for (const [k, v] of Object.entries(extra)) {
    if (v !== undefined) {
      out[k] = v;
      changed = true;
    }
  }
  return changed ? out : base;
}

const SLOW_COMMAND_MS = 5_000;
const LONG_COMMANDS = new Set(["upload", "storage_relocate", "share_sdk_sync", "sound_sync", "denoise_sync", "update_install", "oopz_send_sms", "kook_send_sms"]);
const REPORTED_FAILURES = new Set([
  "restore_session", "oopz_restore_session", "send_direct", "send_message", "upload",
  "share_start", "share_update", "watch_start", "watch_volume",
  "voice_set_mic", "voice_set_deafen", "update_check", "update_install", "storage_switch", "storage_relocate",
]);
let nextWait = 0;

function ipcReason(e: unknown) {
  const message = errorText(e);
  if (/invalid args|invalid type|missing (?:required )?key/i.test(message)) return "命令参数格式不匹配";
  if (/not allowed|denied by|forbidden/i.test(message)) return "命令权限不足";
  if (/command .* not found/i.test(message)) return "命令未注册";
  return "未收到有效的命令响应";
}

async function call<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions, platform?: Platform): Promise<T> {
  if (cmd === "client_log") return tauriInvoke<T>(cmd, args, options);
  const gen = platform === "oopz" ? oopzGeneration() : platform ? generation() : 0;
  const start = performance.now();
  const elapsed = () => Math.round(performance.now() - start);
  const name = platform === "oopz" && !cmd.startsWith("oopz_") ? `oopz/${cmd}` : cmd;
  let wait = "";
  const timer = setTimeout(() => {
    const label = `${name}#${++nextWait}`;
    if (logOnce(`pending:${name}`, `${label} 已等待 ${elapsed()}ms`)) wait = label;
  }, LONG_COMMANDS.has(cmd) ? 30_000 : SLOW_COMMAND_MS);
  try {
    const result = await tauriInvoke<T>(cmd, args, options);
    if (wait) logInfo(`${wait} 完成，共 ${elapsed()}ms`);
    return result;
  } catch (e) {
    const parsed = appError(e);
    if (parsed?.kind === "unauthorized") {
      if (platform === "kook") onUnauthorized(parsed.message, gen);
      if (platform === "oopz") onOopzUnauthorized(parsed.message, gen);
    }
    if (wait) {
      logWarn(`${wait} 未完成，共 ${elapsed()}ms，类型=${parsed?.kind ?? "ipc"}`, !parsed ? ipcReason(e) : REPORTED_FAILURES.has(cmd) ? undefined : parsed.message);
    } else if (!parsed) {
      logUiAnomaly(`ipc:${name}`, `命令通道异常，耗时 ${elapsed()}ms，${ipcReason(e)}`);
    } else if (!REPORTED_FAILURES.has(cmd) && (parsed.kind === "local" || parsed.kind === "uncertain") && parsed.message !== "已取消") {
      logUiAnomaly(`${parsed.kind}:${name}`, `执行失败，耗时 ${elapsed()}ms，${parsed.message}`);
    }
    throw e;
  } finally {
    clearTimeout(timer);
  }
}

export function rawInvoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  return call<T>(cmd, args, options);
}

export function invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  return call<T>(cmd, args, options, "kook");
}

export function invokeOopz<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  return call<T>(cmd, args, options, "oopz");
}

export async function invokePlatform<T>(platform: Platform | undefined, cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!platform || platform === "kook") {
    const payload = platform ? { ...args, platform } : args;
    return invoke<T>(cmd, payload, options);
  }
  return invokeOopz<T>(cmd, { ...args, platform }, options);
}
