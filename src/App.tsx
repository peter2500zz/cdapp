import { Match, Show, Switch, createEffect, on, onCleanup, onMount, untrack } from "solid-js";
import CircleArrowUp from "lucide-solid/icons/circle-arrow-up";
import { DM_VIEW, ui } from "./stores/ui";
import { boot, cancelPassword, guildById, pwPrompt, readCurrent, refreshAccess, reloadChannels, session, setSession, skipRestore } from "./stores/session";
import GuildBar from "./components/layout/GuildBar";
import ChannelSidebar from "./components/layout/ChannelSidebar";
import ChatPane from "./components/layout/ChatPane";
import MemberPane from "./components/layout/MemberPane";
import MembersSlot from "./components/layout/MembersSlot";
import VoiceStage, { stageShown } from "./components/layout/VoiceStage";
import Collapse from "./components/common/Collapse";
import Login from "./components/auth/Login";
import Settings from "./components/settings/Settings";
import PasswordPrompt from "./components/layout/PasswordPrompt";
import ScreenSharePicker, { closeSharePicker } from "./components/layout/ScreenSharePicker";
import ScreenView from "./components/layout/ScreenView";
import { setWatchMode, watch, watching } from "./stores/watch";
import ConnectionBar from "./components/common/ConnectionBar";
import { TipLayer } from "./components/common/Tip";
import { checkPtt, loadAudioPrefs, voiceActive, voicePlatform } from "./stores/voice";
import { installHotkeyGuard, loadHotkeys } from "./stores/hotkey";
import { loadStorage, storage } from "./stores/storage";
import StorageProblem from "./components/common/StorageProblem";
import { dragRegion, titleInset, watchWindow } from "./stores/window";
import WindowControls from "./components/common/WindowControls";
import BootLoader from "./components/common/BootLoader";
import UpdateModal from "./components/common/UpdateModal";
import UserCard from "./components/common/UserCard";
import InviteModals from "./components/invite/InviteModals";
import { closeInviteModals, hasInviteOverlayOpen, resetInviteModals } from "./stores/invite";
import { closeUserCard } from "./stores/userCard";
import MediaViewer from "./components/media/MediaViewer";
import { soundsPending, syncSounds } from "./stores/sounds";
import { closeViewer, viewer } from "./stores/mediaViewer";
import {
  checkOnStartup,
  loadUpdateStatus,
  openUpdatePrompt,
  startPeriodicUpdateCheck,
  updateAvailable,
  updateBootActive,
} from "./stores/updater";
import { isWindows } from "./lib/platform";
import "./styles/theme.css";
import "./styles/layout.css";

export default function App() {
  let stopPeriodicUpdate: (() => void) | null = null;
  let disposed = false;
  onCleanup(() => {
    disposed = true;
    stopPeriodicUpdate?.();
    stopPeriodicUpdate = null;
  });
  onMount(() => {
    void loadStorage().then((info) => {
      if (disposed || info?.status !== "ready") return;
      void loadAudioPrefs();
      void loadHotkeys();
      void syncSounds();
      void loadUpdateStatus().then(() => checkOnStartup());
      stopPeriodicUpdate = startPeriodicUpdateCheck();
      void boot();
    });
  });
  const unwatch = watchWindow();
  onCleanup(() => void unwatch.then((f) => f(), () => {}));
  onCleanup(installHotkeyGuard());
  let lastVoiceRefresh = 0;
  const back = (event: Event) => {
    void checkPtt();
    readCurrent();
    if (session.phase !== "ready" || !ui.view || !session.access[ui.view]) return;
    void refreshAccess(ui.view);
    if (event.type !== "focus" || !session.oopz || (voiceActive() && voicePlatform() === "oopz")) return;
    const guild = guildById(ui.view);
    if (guild?.platform !== "oopz" || !guild.loaded || Date.now() - lastVoiceRefresh < 10_000) return;
    lastVoiceRefresh = Date.now();
    void reloadChannels(guild.id);
  };
  window.addEventListener("focus", back);
  window.addEventListener("blur", back);
  document.addEventListener("visibilitychange", back);
  onCleanup(() => {
    window.removeEventListener("focus", back);
    window.removeEventListener("blur", back);
    document.removeEventListener("visibilitychange", back);
  });
  createEffect(on(() => ui.settings, (v) => !v && readCurrent(), { defer: true }));
  createEffect(() => {
    if (session.phase !== "ready") {
      untrack(() => {
        resetInviteModals();
        cancelPassword();
        closeSharePicker();
      });
    } else if (ui.settings !== null || updateBootActive()) {
      const enteringUpdate = updateBootActive();
      untrack(() => {
        closeInviteModals();
        cancelPassword();
        closeSharePicker();
        closeViewer();
        if (enteringUpdate && watch.mode === "screen") void setWatchMode("stage");
      });
    }
  });
  createEffect(() => {
    if (
      updateBootActive() ||
      ui.settings ||
      viewer.open ||
      hasInviteOverlayOpen() ||
      Boolean(pwPrompt.channelId) ||
      (watching() && (watch.mode === "app" || watch.mode === "screen"))
    ) {
      untrack(() => closeUserCard(false));
    }
  });
  const bootingScreen = () =>
    updateBootActive() ||
    (session.phase === "boot" && !(storage.info && storage.info.status !== "ready")) ||
    soundsPending();
  const showTitleUpdate = () =>
    titleInset() &&
    updateAvailable() &&
    !bootingScreen() &&
    session.phase === "ready" &&
    ui.settings === null &&
    !viewer.open &&
    !(watching() && (watch.mode === "app" || watch.mode === "screen"));

  return (
    <div class={`app ${titleInset() ? "titled" : ""} ${bootingScreen() ? "booting" : ""}`}>
      <Show when={titleInset()}>
        <div class="titlebar">
          <Show when={!(storage.info && storage.info.status !== "ready") && !bootingScreen()}>
            <img src="/icon.svg" alt="" width={20} height={20} draggable={false} />
            <span>CD</span>
          </Show>
        </div>
      </Show>
      <TipLayer />
      <Switch>
        <Match when={storage.info && storage.info.status !== "ready"}><div class="boot"><StorageProblem /></div></Match>
        <Match when={bootingScreen()}><div class="boot"><BootLoader /></div></Match>
        <Match when={session.phase === "restore_failed"}>
          <div class="boot">
            <p>无法连接到服务器</p>
            <p>登录信息已保留</p>
            <div>
              <button class="login-retry" onClick={boot}>重试</button>
              <button class="login-alt" onClick={skipRestore}>前往登录</button>
            </div>
          </div>
        </Match>
        <Match when={session.phase === "login"}><Login /></Match>
        <Match when={session.phase === "ready"}>
          <GuildBar />
          <div class="shell">
            <Show when={session.me || session.oopz}><ConnectionBar /></Show>
            <ChannelSidebar />
            <div class="stage-col">
              <Collapse class="stage-slot" innerClass="stage-slot-inner" open={Boolean(session.me || session.oopz) && stageShown()} trackHeight>
                <VoiceStage />
              </Collapse>
              <div class="stage-row">
                <ChatPane />
                <MembersSlot open={ui.view !== DM_VIEW && ui.showMembers}>
                  <MemberPane />
                </MembersSlot>
              </div>
            </div>
          </div>
          <Show when={ui.settings}><Settings /></Show>
          <Show when={session.me || session.oopz}>
            <PasswordPrompt />
            <ScreenSharePicker />
            <Show when={watching() && (watch.mode === "app" || watch.mode === "screen")}>
              <div class="screen-overlay"><ScreenView /></div>
            </Show>
          </Show>
        </Match>
      </Switch>
      <Show when={session.phase === "ready" && viewer.open && !updateBootActive()}><MediaViewer /></Show>
      <Show when={session.phase === "ready" && !updateBootActive()}><InviteModals /></Show>
      <Show when={session.phase === "ready" && !updateBootActive()}><UserCard /></Show>
      <Show when={session.error && !updateBootActive()}>
        <div class="toast" onClick={() => setSession("error", null)}>{session.error}</div>
      </Show>
      <UpdateModal />
      <Show when={titleInset()}><div class="title-drag" data-tauri-drag-region={dragRegion()} /></Show>
      <Show when={showTitleUpdate()}>
        <button
          type="button"
          class="title-upd-btn"
          aria-label="查看更新"
          onClick={openUpdatePrompt}
        >
          <CircleArrowUp size={14} aria-hidden="true" />
          <span>查看更新</span>
        </button>
      </Show>
      <Show when={isWindows && titleInset()}><WindowControls /></Show>
    </div>
  );
}
