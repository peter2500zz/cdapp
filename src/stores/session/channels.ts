import { batch } from "solid-js";
import { produce, reconcile } from "solid-js/store";
import { api, type Platform, type Raw } from "../../lib/api";
import type { Group, VoiceUser } from "../types";
import { toGroups, voiceUsers } from "./convert";
import { guildOfAny, platformGen, platformMeUser, scopedPlatform, session, setSession } from "./state";

type PresenceChange = { channelId: string; joined: boolean; user: VoiceUser; self: boolean };
type ChannelLoad = { platform: Platform; changes: PresenceChange[] };
const pending = new Map<string, ChannelLoad>();

export function resetChannelLoads(platform?: Platform) {
  for (const [guildId, load] of pending) {
    if (!platform || load.platform === platform) pending.delete(guildId);
  }
}

export async function loadChannels(guildId: string, platform: Platform, gen: number) {
  const load: ChannelLoad = { platform, changes: [] };
  pending.set(guildId, load);
  const current = () => pending.get(guildId) === load && gen === platformGen(platform);
  try {
    const channels = await api.channels(guildId, scopedPlatform(platform));
    const i = session.guilds.findIndex((g) => g.id === guildId);
    if (!current() || i < 0) return false;
    const groups = toGroups(channels, platform === "oopz" ? platformMeUser(platform) : undefined);
    for (const change of load.changes) applyPresence(groups, change);
    batch(() => {
      setSession("guilds", i, "groups", reconcile(groups, { key: "id" }));
      setSession("guilds", i, "loaded", true);
      setSession("guilds", i, "failed", false);
    });
    return true;
  } catch (e) {
    if (current()) throw e;
    return false;
  } finally {
    if (pending.get(guildId) === load) pending.delete(guildId);
  }
}

function applyPresence(groups: Group[], { channelId, joined, user, self }: PresenceChange) {
  for (const group of groups) {
    for (const ch of group.channels) {
      if (ch.type !== "voice" || (!joined && ch.id !== channelId)) continue;
      const index = ch.users?.findIndex((u) => u.id === user.id) ?? -1;
      if (joined && ch.id === channelId) {
        const users = ch.users ??= [];
        if (index < 0) users.push(user);
        else if (!self) users[index] = user;
      } else if (index >= 0) {
        ch.users?.splice(index, 1);
      }
    }
  }
}

export function onVoicePresence(body: Raw, joined: boolean, platform?: Platform) {
  const channelId = String(body.channel?.id ?? "");
  const guildId = String(body.channel?.guild_id ?? "") || guildOfAny(channelId)?.id;
  const gi = session.guilds.findIndex((g) => g.id === guildId);
  if (!channelId || gi < 0) return;
  const guild = session.guilds[gi];
  if (platform && (guild.platform ?? "kook") !== platform) return;
  const me = guild.platform === "oopz" ? platformMeUser("oopz") : undefined;
  const [user] = voiceUsers([body], me);
  if (!user) return;
  const change = { channelId, joined, user, self: user.id === me?.id };
  if (change.self) pending.get(guild.id)?.changes.push(change);
  setSession("guilds", gi, "groups", produce((groups) => applyPresence(groups, change)));
}
