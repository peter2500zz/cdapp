import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto, calls, hold, installSessionMocks, release, resetOopzSession, vraw,
} from "./helpers/sessionFixture";

installSessionMocks();

const { channelById, logout, onEvent, reloadChannels, selectGuild, setOopzSession, setSession } = await import("../session");
const { voice } = await import("../voice");

const self = { uid: "o1", pid: "1001", name: "本人", avatar: "avatar" };
const peer = { id: "ou2", username: "队友" };
const snapshot = (withSelf = false) => [
  vraw("ov1", [], { users: withSelf ? [peer, { id: self.uid }] : [peer] }),
  vraw("ov2"),
];
const users = (id: string) => channelById(id)?.channel.users ?? [];
const presence = (id: string, joined: boolean) => onEvent({
  platform: "oopz", type: "SYS_MSG", content: {
    type: joined ? "joined_channel" : "exited_channel",
    body: { id: self.uid, channel: { id, guild_id: "og1" } },
  },
});

beforeAll(() => installSessionMocks());
beforeEach(async () => {
  await resetOopzSession(logout, 0);
  setOopzSession(self);
  setSession({
    phase: "ready",
    guilds: [{ id: "og1", name: "域", platform: "oopz", groups: [] }],
  });
  auto.channels = () => snapshot();
});

test("另一端已在语音，首屏按本人 UID 补齐名称和头像，不在本端进房", async () => {
  auto.channels = () => snapshot(true);
  await selectGuild("og1");
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id, self.uid]);
  expect(users("ov1")[1]).toMatchObject({ name: self.name, avatar: self.avatar, pid: self.pid });
  expect(voice.phase).toBe("idle");
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
});

test("另一端换频道后迟到的旧频道退出不清除新位置，重复事件不增加人数", async () => {
  await selectGuild("og1");
  presence("ov1", true);
  presence("ov2", true);
  presence("ov2", true);
  presence("ov1", false);
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id]);
  expect(users("ov2").map((u) => u.id)).toEqual([self.uid]);
  presence("ov2", false);
  expect(users("ov2")).toEqual([]);
});

test("重复进房保留本人的域昵称和共享状态，不受其他平台同名频道的退出影响", async () => {
  auto.channels = () => [vraw("ov1", [], {
    users: [peer, { id: self.uid, nickname: "域昵称", live_info: { in_live: true, resolution: 720 } }],
  })];
  await selectGuild("og1");
  presence("ov1", true);
  onEvent({
    platform: "kook", type: "SYS_MSG", content: {
      type: "exited_channel", body: { id: self.uid, channel: { id: "ov1", guild_id: "og1" } },
    },
  });
  expect(users("ov1")).toHaveLength(2);
  expect(users("ov1")[1]).toMatchObject({ name: "域昵称", live: { resolution: 720 } });
});

test("首次加载期间另一端进房，较早的成员列表只含队友时仍显示本人", async () => {
  hold.add("channels");
  const load = selectGuild("og1");
  presence("ov1", true);
  release("channels", snapshot());
  await load;
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id, self.uid]);
  expect(users("ov1")[1]?.name).toBe(self.name);
  expect(voice.phase).toBe("idle");
});

test("并发刷新完成后，迟到的首次加载结果不会再次覆盖本人位置", async () => {
  hold.add("channels");
  const first = selectGuild("og1");
  hold.clear();
  auto.channels = () => snapshot(true);
  await reloadChannels("og1");
  release("channels", snapshot());
  await first;
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id, self.uid]);
});

test("刷新期间的进退房比旧快照更新，后续完整刷新仍以服务器为准", async () => {
  await selectGuild("og1");
  hold.add("channels");
  const join = reloadChannels("og1");
  presence("ov1", true);
  release("channels", snapshot());
  await join;
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id, self.uid]);
  const leave = reloadChannels("og1");
  presence("ov1", false);
  release("channels", snapshot(true));
  await leave;
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id]);
  hold.clear();
  presence("ov1", true);
  await reloadChannels("og1");
  expect(users("ov1").map((u) => u.id)).toEqual([peer.id]);
});
