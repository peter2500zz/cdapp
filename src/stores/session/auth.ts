import {
  api,
  errorText,
  setOopzUnauthorizedHandler,
  setUnauthorizedHandler,
  type OopzProfile,
  type Raw,
} from "../../lib/api";
import { loadCustomGames } from "../activity";
import { resetInviteModals } from "../inviteState";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { loadShareAudio } from "../share";
import { loadStageCollapsed, setUi, ui } from "../ui";
import { closeUserCard, resetUserCard } from "../userCard";
import { clearAgoraFallback, loadPeerVolumes, voice } from "../voice";
import {
  authRuntime,
  clearOopzData,
  expiredNotice,
  rememberOopz,
  reset,
  resetKook,
  teardownWhenNoKook,
} from "./authReset";
import { remember, toUser } from "./convert";
import { loadDms } from "./dm";
import { loadOpenFolders, loadRailOrder } from "./folders";
import { startGateway } from "./gateway";
import { loadGuilds, loadOopzGuilds, syncActivePlatform } from "./nav";
import { report, session, setSession, st } from "./state";
import { syncUnread } from "./unread";

export { reset };

async function enterOopz(prefsOwner = false) {
  const profile = session.oopz;
  const gen = st.oopzAccount;
  if (!profile) return;
  const needGateway = authRuntime.oopzEnteredAccount !== gen;
  authRuntime.oopzEnteredAccount = gen;
  clearAgoraFallback();
  rememberOopz(profile);
  void loadOpenFolders("oopz", profile.uid);
  if (session.me) void loadRailOrder();
  if (prefsOwner) {
    syncActivePlatform("oopz");
    void loadPeerVolumes(profile.uid);
    void loadShareAudio(profile.uid);
    void loadStageCollapsed(profile.uid);
  }
  if (needGateway) {
    try {
      await startGateway(gen, "oopz");
    } catch (e) {
      if (gen === st.oopzAccount && !session.me) report(e);
    }
    if (gen !== st.oopzAccount) return;
  }
  await loadOopzGuilds();
  if (gen !== st.oopzAccount) return;
  await loadDms();
}

export async function boot() {
  reset("boot");
  const gen = st.account;
  const [kookRes, oopzRes] = await Promise.allSettled([
    api.restoreSession(),
    api.oopzRestoreSession(),
  ]);
  if (gen !== st.account) return;

  const kook = kookRes.status === "fulfilled" ? (kookRes.value ?? { status: "none" as const }) : null;
  const oopz = oopzRes.status === "fulfilled" ? (oopzRes.value ?? { status: "none" as const }) : null;

  const oopzNotice =
    oopz?.status === "expired"
      ? expiredNotice(oopz.message)
      : oopzRes.status === "rejected"
        ? errorText(oopzRes.reason)
        : null;
  const kookNotice =
    kook?.status === "expired"
      ? expiredNotice(kook.message)
      : kookRes.status === "rejected"
        ? errorText(kookRes.reason)
        : null;

  if (oopz?.status === "ready") {
    setSession({ oopz: oopz.me, oopzNotice: null });
    rememberOopz(oopz.me);
  } else if (oopzNotice) {
    setSession("oopzNotice", oopzNotice);
  }

  if (kook?.status === "ready") {
    const enteredGen = st.account + 1;
    await enter(kook.me);
    if (st.account === enteredGen && session.phase === "ready") {
      if (oopzRes.status === "rejected") {
        setSession("error", `OOPZ 登录恢复失败：${errorText(oopzRes.reason)}`);
      } else if (oopz?.status === "ready" && session.oopz?.uid === oopz.me.uid) {
        void enterOopz(false);
      }
    }
    return;
  }

  if (oopz?.status === "ready") {
    const kookErr =
      kookRes.status === "rejected" ? `KOOK 登录恢复失败：${errorText(kookRes.reason)}` : null;
    setSession({
      phase: "ready",
      notice: kookNotice,
      error: kookErr,
      loginTarget: null,
    });
    await enterOopz(true);
    if (kookErr && !session.error) setSession("error", kookErr);
    return;
  }

  if (kookRes.status === "rejected" || oopzRes.status === "rejected") {
    const firstErr =
      kookRes.status === "rejected" ? kookRes.reason : (oopzRes as PromiseRejectedResult).reason;
    setSession({ phase: "restore_failed", error: errorText(firstErr) });
    return;
  }

  setSession({ phase: "login", notice: kookNotice });
}

export async function enter(meRaw?: Raw) {
  const gen = ++st.account;
  authRuntime.pendingKookRaw = null;
  try {
    const me = toUser(
      meRaw ??
        (await api.me(session.oopz || st.oopzLoggingOutGen === st.oopzAccount ? "kook" : undefined)),
    );
    if (gen !== st.account) return;
    me.online = true;
    remember(me);
    authRuntime.kookEnteredAccount = gen;
    clearAgoraFallback();
    resetInviteModals("kook");
    resetUserCard("kook");
    setSession({ me, phase: "ready", notice: null, error: null, loginTarget: null });
    void loadOpenFolders("kook", me.id);
    if (session.oopz) void loadRailOrder();
    void loadPeerVolumes(me.id);
    void loadShareAudio(me.id);
    void loadStageCollapsed(me.id);
    await startGateway(gen, "kook");
  } catch (e) {
    if (gen !== st.account) return;
    if (session.phase !== "ready") {
      setSession({ phase: "login", notice: `登录失败：${errorText(e)}` });
      return;
    }
    report(e);
  }
  if (gen === st.account) await Promise.all([loadGuilds(), syncUnread("kook"), loadDms()]);
}

export async function loginKookComplete(meRaw?: Raw): Promise<boolean> {
  const gen = st.account;
  const task = (async () => {
    try {
      const raw =
        meRaw ??
        (await api.me(session.oopz || st.oopzLoggingOutGen === st.oopzAccount ? "kook" : undefined));
      if (gen !== st.account) return false;
      const me = toUser(raw);
      me.online = true;
      remember(me);
      authRuntime.pendingKookRaw = raw;
      clearAgoraFallback();
      setSession({ me, notice: null, error: null, loginTarget: session.loginTarget === "kook" ? null : session.loginTarget });
      return true;
    } catch (e) {
      if (gen !== st.account) return false;
      setSession("notice", `登录失败：${errorText(e)}`);
      return false;
    }
  })();
  authRuntime.kookLoginPending = task;
  try {
    return await task;
  } finally {
    if (authRuntime.kookLoginPending === task) authRuntime.kookLoginPending = null;
  }
}

export function setOopzSession(profile: OopzProfile) {
  st.oopzAccount++;
  authRuntime.oopzEnteredAccount = -1;
  st.oopzLoadedUid = "";
  clearAgoraFallback();
  resetInviteModals("oopz");
  resetUserCard("oopz");
  rememberOopz(profile);
  setSession({ oopz: profile, oopzNotice: null, error: null });
}

export async function enterWorkspace() {
  if (authRuntime.workspacePending) return authRuntime.workspacePending;
  const gen = st.account;
  const oopzGen = st.oopzAccount;
  const task = (async () => {
    if (authRuntime.kookLoginPending) await authRuntime.kookLoginPending.catch(() => false);
    if (gen !== st.account) return;
    if (!session.me && !session.oopz) return;
    if (session.me && authRuntime.kookEnteredAccount !== st.account) {
      await enter(authRuntime.pendingKookRaw ?? undefined);
      if (
        st.account === gen + 1 &&
        authRuntime.kookEnteredAccount === st.account &&
        oopzGen === st.oopzAccount &&
        session.oopz &&
        (authRuntime.oopzEnteredAccount !== st.oopzAccount ||
          st.oopzLoadedUid !== session.oopz.uid)
      ) {
        void enterOopz(false);
      }
      return;
    }
    setSession({ phase: "ready", error: null, loginTarget: null });
    if (
      oopzGen === st.oopzAccount &&
      session.oopz &&
      (authRuntime.oopzEnteredAccount !== st.oopzAccount ||
        st.oopzLoadedUid !== session.oopz.uid)
    ) {
      if (session.me) void enterOopz(false);
      else await enterOopz(true);
    }
  })();
  authRuntime.workspacePending = task;
  try {
    await task;
  } finally {
    if (authRuntime.workspacePending === task) authRuntime.workspacePending = null;
  }
}

export function openPlatformLogin(target: "kook" | "oopz") {
  resetInviteModals();
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  setUi("settings", null);
  setSession({ phase: "login", loginTarget: target });
}

export async function logoutKook() {
  const stayReady = session.phase === "ready" && session.oopz !== null;
  const keepSettings = stayReady && ui.settings !== null;
  resetKook(stayReady ? "ready" : "login", null, keepSettings);
  await api.logout().catch(report);
  if (session.oopz) void loadCustomGames();
}

export async function logoutOopz() {
  const wasLogin = session.phase === "login";
  const hadOopz = session.oopz !== null;
  clearOopzData();
  const outGen = hadOopz ? st.oopzAccount : -1;
  if (hadOopz) st.oopzLoggingOutGen = outGen;
  setSession({ oopz: null, oopzNotice: null });
  if (!session.me) teardownWhenNoKook(wasLogin);
  try {
    await api.oopzLogout().catch(report);
  } finally {
    if (hadOopz && st.oopzLoggingOutGen === outGen) st.oopzLoggingOutGen = -1;
  }
}

export async function logout() {
  const hadOopz = session.oopz !== null;
  reset("login");
  await Promise.all([
    api.logout().catch(report),
    hadOopz ? api.oopzLogout().catch(report) : Promise.resolve(),
  ]);
}

export async function logoutAll() {
  reset("login");
  await Promise.all([
    api.logout().catch(report),
    api.oopzLogout().catch(report),
  ]);
}

export function expire(message: string, gen = st.account) {
  if (
    gen !== st.account ||
    (session.phase !== "ready" && session.phase !== "login") ||
    !session.me
  ) {
    return;
  }
  const shouldLeaveKook = voice.platform !== "oopz";
  const hadOopz = session.oopz !== null;
  const notice = expiredNotice(message);
  if (session.phase === "ready" && !hadOopz) {
    reset("login", notice);
    if (shouldLeaveKook) api.voiceLeave().catch(() => {});
    return;
  }
  const keepSettings = session.phase === "ready" && ui.settings !== null;
  resetKook(session.phase, notice, keepSettings);
  setSession("error", expiredNotice(message, "KOOK 登录已失效"));
  if (shouldLeaveKook) api.voiceLeave(hadOopz ? "kook" : undefined).catch(() => {});
  if (hadOopz && keepSettings && ui.settings === "activity") void loadCustomGames();
}
setUnauthorizedHandler(expire, () => st.account);

export function expireOopz(message: string, gen = st.oopzAccount) {
  if (
    gen !== st.oopzAccount ||
    (session.phase !== "ready" && session.phase !== "login") ||
    !session.oopz
  ) {
    return;
  }
  const leaveOopzVoice = voice.platform === "oopz";
  const wasLogin = session.phase === "login";
  const msg = expiredNotice(message);
  clearOopzData();
  if (leaveOopzVoice) api.voiceLeave("oopz").catch(() => {});
  if (!session.me) {
    teardownWhenNoKook(wasLogin);
    setSession({
      oopz: null,
      oopzNotice: msg,
      ...(wasLogin ? { error: expiredNotice(message, "OOPZ 登录已失效") } : {}),
    });
    return;
  }
  setSession({ oopz: null, oopzNotice: msg, error: expiredNotice(message, "OOPZ 登录已失效") });
}
setOopzUnauthorizedHandler(expireOopz, () => st.oopzAccount);

export function skipRestore() {
  reset("login");
}
