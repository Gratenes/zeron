/**
 * Minimal username / card / onboarding routes, so zgx setup (look →
 * username → card → organization) can finish against this edge on builds
 * that predate the "edge without usernames" skip.
 *
 *  - GET  /username                 — { username } (null when unclaimed)
 *  - GET  /username/check?username= — { available, reason? }
 *  - POST /username { username }    — claims it; answers the card
 *  - GET  /cards/:name              — that card (public), 404 when unknown
 *  - GET  /onboarding               — { done: { id: true } }
 *  - POST /onboarding { done: [ids] } — records ids; answers as GET
 *
 * Stored in the BLOBS bucket under `profiles/`. The user id is always the
 * bearer's `sub`.
 */
import { bearerFromRequest, verifyToken } from "./auth";
import type { Env } from "./env";

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });

const NAME_RE = /^[a-z0-9](?:[a-z0-9_-]{1,28}[a-z0-9])$/;
const RESERVED = new Set(["admin", "root", "zeron", "support", "help", "api", "www", "system"]);

type Card = { username: string; userNumber: number; joinedOn: string; badges: unknown[]; scene: number };

const byUser = (id: string) => `profiles/users/${id}.json`;
const byName = (name: string) => `profiles/names/${name}.json`;
const doneKey = (id: string) => `profiles/onboarding/${id}.json`;

const readJson = async <T>(env: Env, key: string): Promise<T | undefined> => {
  const obj = await env.BLOBS.get(key);
  return obj ? ((await obj.json()) as T) : undefined;
};
const writeJson = (env: Env, key: string, value: unknown) =>
  env.BLOBS.put(key, JSON.stringify(value), { httpMetadata: { contentType: "application/json" } });

const checkName = (name: string): string | undefined =>
  !NAME_RE.test(name) ? "invalid" : RESERVED.has(name) ? "reserved" : undefined;

export const handleProfileRoute = async (request: Request, env: Env, url: URL): Promise<Response | undefined> => {
  const parts = url.pathname.split("/").filter(Boolean);
  const head = parts[0];
  if (head !== "username" && head !== "cards" && head !== "onboarding") return undefined;

  if (head === "cards" && parts.length === 2 && request.method === "GET") {
    const stored = await readJson<Card & { userId?: string }>(env, byName(decodeURIComponent(parts[1]).toLowerCase()));
    if (!stored) return json({ error: "not found" }, 404);
    const { userId: _owner, ...card } = stored;
    return json(card);
  }

  const token = bearerFromRequest(request);
  const caller = token ? await verifyToken(env, token) : undefined;
  if (!caller) return json({ error: "invalid or missing bearer token" }, 401);
  const userId = caller.userId;

  if (head === "username" && parts.length === 1 && request.method === "GET") {
    const mine = await readJson<Card>(env, byUser(userId));
    return json({ username: mine?.username ?? null });
  }

  if (head === "username" && parts[1] === "check" && parts.length === 2 && request.method === "GET") {
    const name = (url.searchParams.get("username") ?? "").trim().toLowerCase();
    const bad = checkName(name);
    if (bad) return json({ available: false, reason: bad });
    const owner = await readJson<Card & { userId?: string }>(env, byName(name));
    if (owner && owner.userId !== userId) return json({ available: false, reason: "taken" });
    return json({ available: true });
  }

  if (head === "username" && parts.length === 1 && request.method === "POST") {
    let body: { username?: unknown } | undefined;
    try {
      body = (await request.json()) as { username?: unknown };
    } catch {
      body = undefined;
    }
    if (typeof body?.username !== "string") return json({ error: "invalid" }, 400);
    const name = body.username.trim().toLowerCase();
    const bad = checkName(name);
    if (bad === "invalid") return json({ error: "invalid" }, 400);
    if (bad === "reserved") return json({ error: "reserved_username" }, 403);
    const mine = await readJson<Card>(env, byUser(userId));
    if (mine) return mine.username === name ? json(mine) : json({ error: "already_claimed" }, 409);
    const owner = await readJson<Card & { userId?: string }>(env, byName(name));
    if (owner && owner.userId !== userId) return json({ error: "username_taken" }, 409);
    const card: Card = {
      username: name,
      userNumber: Math.floor(Date.now() / 1000) % 100000,
      joinedOn: new Date().toISOString().slice(0, 10),
      badges: [],
      scene: 0
    };
    await writeJson(env, byName(name), { ...card, userId });
    await writeJson(env, byUser(userId), card);
    return json(card);
  }

  if (head === "onboarding" && parts.length === 1) {
    const current = (await readJson<{ done: string[] }>(env, doneKey(userId)))?.done ?? [];
    const asObject = (ids: string[]) => ({ done: Object.fromEntries(ids.map((id) => [id, true])) });
    if (request.method === "GET") return json(asObject(current));
    if (request.method === "POST") {
      let body: { done?: unknown } | undefined;
      try {
        body = (await request.json()) as { done?: unknown };
      } catch {
        body = undefined;
      }
      if (!Array.isArray(body?.done) || !body.done.every((d) => typeof d === "string")) {
        return json({ error: "invalid" }, 400);
      }
      const done = [...new Set([...current, ...(body.done as string[])])];
      await writeJson(env, doneKey(userId), { done });
      return json(asObject(done));
    }
  }

  return json({ error: "not found" }, 404);
};
