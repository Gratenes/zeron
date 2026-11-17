/**
 * KeyDirectory — one Durable Object (`keys1`) holding what the device stamp
 * (device-link.ts) needs from upstream's UserDirectory, and nothing else:
 *
 * - `plugin_keys`: each engine's ed25519 signing key, bound to the account
 *   it registered under and the device it registered from. Revoked rows
 *   stay. At most `PLUGIN_KEYS_PER_DAY` new ones a user a day.
 * - `step_ups`: the hash of each live sign-in ticket (step-up.ts). A new key
 *   spends one.
 *
 * The two tables use upstream's schemas and the method bodies are upstream's
 * (user-directory.ts), minus what needs users or usernames: no account
 * deletion check, and `pluginKey` has no username to vouch with, so a key
 * is never `verified` and only its owner can look it up.
 *
 * A separate class from upstream's `UserDirectory` on purpose: this edge's
 * deployed migrations stop at v4, and upstream's v5/v6 tags mean other
 * classes. Its own tag keeps both paths open.
 */
import { DurableObject } from "cloudflare:workers";
import type { Env } from "./env";

export const KEY_DIRECTORY_NAME = "keys1";
export const PLUGIN_KEYS_PER_DAY = 20;

export type PluginKeyRegistration = "registered" | "key_taken" | "key_revoked" | "rate_limited" | "step_up_required";

/** `GET /plugin-keys/:key`: who signed with it, never their user id. */
export interface PluginKeyLookup {
  readonly key: string;
  /** Always null here: this edge keeps no usernames. */
  readonly username: string | null;
  /** Whether it's the viewer's own key. */
  readonly mine: boolean;
  readonly revoked: boolean;
  /** Always false here: nothing vouches for a key without a username. */
  readonly verified: boolean;
  /** `pluginKeyFingerprint`: what a person compares. */
  readonly fingerprint: string;
  readonly firstSeen: number;
  readonly revokedAt: number | null;
}

/** One of the caller's keys in `GET /plugin-keys`. Times are epoch ms. */
export interface PluginKeyRow {
  readonly key: string;
  readonly fingerprint: string;
  readonly deviceId: string | null;
  readonly createdAt: number;
  readonly revokedAt: number | null;
}

/** A key's fingerprint: the first 16 bytes of SHA-256 over the raw key,
 * lowercase hex in groups of four (`3f9a 0c12 …`). */
export const pluginKeyFingerprint = async (key: string): Promise<string> => {
  const raw = Uint8Array.from(atob(key.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", raw)).subarray(0, 16);
  const hex = [...digest].map((b) => b.toString(16).padStart(2, "0")).join("");
  return hex.match(/.{4}/g)!.join(" ");
};

export class KeyDirectory extends DurableObject<Env> {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.ctx.storage.sql.exec(`CREATE TABLE IF NOT EXISTS plugin_keys (
      key TEXT PRIMARY KEY, user_id TEXT NOT NULL, device_id TEXT,
      created_at INTEGER NOT NULL, revoked_at INTEGER)`);
    this.ctx.storage.sql.exec("CREATE INDEX IF NOT EXISTS plugin_keys_user ON plugin_keys(user_id)");
    this.ctx.storage.sql.exec(`CREATE TABLE IF NOT EXISTS step_ups (
      token_hash TEXT PRIMARY KEY, user_id TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL)`);
    this.ctx.storage.sql.exec("CREATE INDEX IF NOT EXISTS step_ups_user ON step_ups(user_id)");
  }

  /** Mint a sign-in's step-up ticket (step-up.ts) for `userId`: store its
   * hash, keep at most `max` live per user (oldest go), drop expired ones. */
  issueStepUp(userId: string, tokenHash: string, ttlMs: number, max: number): number {
    const now = Date.now();
    const expiresAt = now + ttlMs;
    this.ctx.storage.transactionSync(() => {
      this.ctx.storage.sql.exec("DELETE FROM step_ups WHERE expires_at <= ?", now);
      this.ctx.storage.sql.exec(
        "INSERT INTO step_ups (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
        tokenHash,
        userId,
        now,
        expiresAt
      );
      this.ctx.storage.sql.exec(
        `DELETE FROM step_ups WHERE user_id = ? AND token_hash NOT IN
           (SELECT token_hash FROM step_ups WHERE user_id = ? ORDER BY created_at DESC, token_hash LIMIT ?)`,
        userId,
        userId,
        max
      );
    });
    return expiresAt;
  }

  /** Use up a live ticket of `userId`'s; false when it isn't one. */
  useStepUp(userId: string, tokenHash: string | undefined): boolean {
    if (!tokenHash) return false;
    return (
      this.ctx.storage.sql
        .exec(
          "DELETE FROM step_ups WHERE token_hash = ? AND user_id = ? AND expires_at > ? RETURNING token_hash",
          tokenHash,
          userId,
          Date.now()
        )
        .toArray().length > 0
    );
  }

  /** Bind a plugin signing key (proof already checked) to `userId`. A new
   * key needs a sign-in's step-up ticket (`stepUpHash`, step-up.ts), used up
   * here. The same key again from its owner is a no-op that succeeds without
   * one, so an engine can retry a registration whose answer it lost. A
   * revoked key stays revoked. */
  registerPluginKey(userId: string, key: string, deviceId: string | null, stepUpHash?: string): PluginKeyRegistration {
    return this.ctx.storage.transactionSync((): PluginKeyRegistration => {
      const [row] = this.ctx.storage.sql.exec("SELECT user_id, revoked_at FROM plugin_keys WHERE key = ?", key).toArray();
      if (row) {
        if (row.user_id !== userId) return "key_taken";
        return row.revoked_at === null ? "registered" : "key_revoked";
      }
      const now = Date.now();
      const today = this.ctx.storage.sql
        .exec("SELECT COUNT(*) AS n FROM plugin_keys WHERE user_id = ? AND created_at > ?", userId, now - 86_400_000)
        .one().n as number;
      if (today >= PLUGIN_KEYS_PER_DAY) return "rate_limited";
      if (!this.useStepUp(userId, stepUpHash)) return "step_up_required";
      this.ctx.storage.sql.exec(
        "INSERT INTO plugin_keys (key, user_id, device_id, created_at) VALUES (?, ?, ?, ?)",
        key,
        userId,
        deviceId,
        now
      );
      return "registered";
    });
  }

  /** The key as `viewerId` may see it: only its owner's, never a user id.
   * Read straight from storage on every call, so a revocation shows at once. */
  async pluginKey(key: string, viewerId: string): Promise<PluginKeyLookup | undefined> {
    const [row] = this.ctx.storage.sql.exec("SELECT user_id, created_at, revoked_at FROM plugin_keys WHERE key = ?", key).toArray();
    if (!row) return undefined;
    const mine = row.user_id === viewerId;
    const revoked = row.revoked_at !== null;
    // Upstream: to anyone but the owner, a live key whose owner has no
    // username reads as unknown. Nobody has one here.
    if (!mine && !revoked) return undefined;
    return {
      key,
      username: null,
      mine,
      revoked,
      verified: false,
      fingerprint: await pluginKeyFingerprint(key),
      firstSeen: row.created_at as number,
      revokedAt: row.revoked_at as number | null
    };
  }

  /** The device a live key of `userId`'s was registered from (device-link.ts),
   * or null: not theirs, revoked, or registered without one. */
  pluginKeyDevice(key: string, userId: string): string | null {
    const [row] = this.ctx.storage.sql
      .exec("SELECT device_id FROM plugin_keys WHERE key = ? AND user_id = ? AND revoked_at IS NULL", key, userId)
      .toArray();
    return (row?.device_id as string | null | undefined) ?? null;
  }

  /** A user's plugin keys, oldest first, revoked ones included. With `since`
   * (epoch ms), only those registered or revoked after it. */
  async pluginKeys(userId: string, since?: number): Promise<PluginKeyRow[]> {
    const rows = this.ctx.storage.sql
      .exec(
        `SELECT key, device_id, created_at, revoked_at FROM plugin_keys WHERE user_id = ?
           AND (? IS NULL OR created_at > ? OR revoked_at > ?) ORDER BY created_at, key`,
        userId,
        since ?? null,
        since ?? null,
        since ?? null
      )
      .toArray();
    return Promise.all(
      rows.map(async (row) => ({
        key: row.key as string,
        fingerprint: await pluginKeyFingerprint(row.key as string),
        deviceId: row.device_id as string | null,
        createdAt: row.created_at as number,
        revokedAt: row.revoked_at as number | null
      }))
    );
  }

  /** Revoke one of the user's keys (the first revocation's time stays).
   * False when the key isn't theirs. */
  revokePluginKey(userId: string, key: string): boolean {
    const [row] = this.ctx.storage.sql.exec("SELECT user_id FROM plugin_keys WHERE key = ?", key).toArray();
    if (row?.user_id !== userId) return false;
    this.ctx.storage.sql.exec("UPDATE plugin_keys SET revoked_at = COALESCE(revoked_at, ?) WHERE key = ?", Date.now(), key);
    return true;
  }
}

export const keyDirectoryStub = (env: Pick<Env, "KEY_DIRECTORY">) =>
  env.KEY_DIRECTORY ? env.KEY_DIRECTORY.get(env.KEY_DIRECTORY.idFromName(KEY_DIRECTORY_NAME)) : undefined;
