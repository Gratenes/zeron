/**
 * `/vault/:orgId/*` on this edge, end to end against the REAL vault
 * (edge/vault's VaultApi and its Durable Objects, run in-process behind a
 * real service binding): the calls an engine makes for `zeron mcp add` and
 * for using the connection afterwards. Before this route existed every one
 * of them fell through to the edge's catch-all `{"error":"not_found"}` 404,
 * which the engine printed as `vault error: not_found (HTTP 404)`.
 */
import { SELF } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { handleVaultRoute } from "../../src/vault-routes";
import { makeDevice } from "../../vault/test/support";

const ORG = "org1";
const TRIPO = "mcp:tripo";
const TRIPO_PATH = `/vault/${ORG}/connections/${encodeURIComponent(TRIPO)}`;

const newUser = () => `user_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;

const call = (method: string, path: string, bearer: string | undefined, body?: unknown) =>
  SELF.fetch(`https://edge.test${path}`, {
    method,
    headers: {
      ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
      ...(body !== undefined ? { "content-type": "application/json" } : {})
    },
    ...(body !== undefined ? { body: JSON.stringify(body) } : {})
  });

/** The body `zeron mcp add --url … --name tripo [--auth none]` sends. */
const addBody = (authKind: "none" | "oauth", material?: unknown) => ({
  name: "tripo",
  url: "https://msapi.tripo3d.ai/mcp",
  transport: "http",
  enabled: true,
  authKind,
  authorizedDevices: ["*"],
  ...(material !== undefined ? { material } : {})
});

let lastTs = 0;
const nextTs = () => (lastTs = Math.max(Date.now(), lastTs + 1));

/** A laptop engine: enrolled device key, signs connection grants. */
const laptop = async (userId: string) => {
  const device = await makeDevice(`laptop-${crypto.randomUUID().slice(0, 8)}`);
  const bearer = `${userId}@${ORG}`;
  const enrolled = await call("POST", `/vault/${ORG}/devices/enroll`, bearer, {
    deviceId: device.deviceId,
    kind: "laptop",
    publicKey: device.publicKey
  });
  expect(enrolled.status).toBe(200);
  const grant = async (id: string) => {
    const ts = nextTs();
    return call("POST", `/vault/${ORG}/connections/grant`, bearer, {
      id,
      deviceId: device.deviceId,
      ts,
      sig: await device.grantSig(userId, `conn:${id}`, ts)
    });
  };
  return { device, bearer, grant };
};

describe("/vault routes → the real vault over the VAULT binding", () => {
  it("adds, lists, grants and removes an unauthenticated MCP server (`--auth none`)", async () => {
    const userId = newUser();
    const { bearer, grant } = await laptop(userId);

    const empty = await call("GET", `/vault/${ORG}/connections?kind=mcp`, bearer);
    expect(empty.status).toBe(200);
    expect(await empty.json()).toEqual({ disabled: false, connections: [] });

    const put = await call("PUT", TRIPO_PATH, bearer, addBody("none"));
    expect(put.status).toBe(200);
    expect(await put.json()).toMatchObject({
      id: TRIPO,
      kind: "mcp",
      name: "tripo",
      url: "https://msapi.tripo3d.ai/mcp",
      authKind: "none",
      authorizedDevices: ["*"]
    });

    const listed = (await (await call("GET", `/vault/${ORG}/connections?kind=mcp`, bearer)).json()) as {
      connections: { id: string }[];
    };
    expect(listed.connections.map((c) => c.id)).toEqual([TRIPO]);

    const granted = await grant(TRIPO);
    expect(granted.status).toBe(200);
    expect(await granted.json()).toMatchObject({ id: TRIPO, url: "https://msapi.tripo3d.ai/mcp", headers: {} });

    const deleted = await call("DELETE", TRIPO_PATH, bearer);
    expect(await deleted.json()).toEqual({ deleted: true });
    const after = (await (await call("GET", `/vault/${ORG}/connections?kind=mcp`, bearer)).json()) as {
      connections: unknown[];
    };
    expect(after.connections).toEqual([]);
  });

  it("keeps one OAuth client + tokens per server, sealed, and grants the bearer to every enrolled device", async () => {
    const userId = newUser();
    const first = await laptop(userId);
    const second = await laptop(userId);
    const material = {
      kind: "oauth",
      accessToken: "at-tripo",
      refreshToken: "rt-tripo",
      tokenType: "Bearer",
      expiresAt: Date.now() + 3_600_000,
      tokenEndpoint: "https://auth.tripo3d.ai/oauth/token",
      clientId: "client-shared-by-every-device"
    };
    const put = await call("PUT", TRIPO_PATH, first.bearer, addBody("oauth", material));
    expect(put.status).toBe(200);
    const view = (await put.json()) as Record<string, unknown>;
    expect(view).toMatchObject({ id: TRIPO, authKind: "oauth", status: "connected" });
    // The view never carries material.
    expect(JSON.stringify(view)).not.toContain("at-tripo");
    expect(JSON.stringify(view)).not.toContain("rt-tripo");

    for (const engine of [first, second]) {
      const granted = await engine.grant(TRIPO);
      expect(granted.status).toBe(200);
      const body = (await granted.json()) as { headers: Record<string, string> };
      expect(body.headers).toEqual({ Authorization: "Bearer at-tripo" });
      // Grants hand out the access token only, never the refresh token.
      expect(JSON.stringify(body)).not.toContain("rt-tripo");
    }
  });

  it("scopes connections to the caller: another user in the org sees none of them", async () => {
    const owner = await laptop(newUser());
    expect((await call("PUT", TRIPO_PATH, owner.bearer, addBody("none"))).status).toBe(200);
    const otherId = newUser();
    const other = await laptop(otherId);
    const theirs = (await (await call("GET", `/vault/${ORG}/connections?kind=mcp`, other.bearer)).json()) as {
      connections: unknown[];
    };
    expect(theirs.connections).toEqual([]);
    expect((await other.grant(TRIPO)).status).toBe(404);
  });

  it("refuses the wrong org, no bearer, unsigned grants and malformed bodies", async () => {
    const userId = newUser();
    const bearer = `${userId}@${ORG}`;
    expect((await call("GET", `/vault/other-org/connections?kind=mcp`, bearer)).status).toBe(403);
    expect((await call("GET", `/vault/${ORG}/connections?kind=mcp`, userId)).status).toBe(403);
    expect((await call("GET", `/vault/${ORG}/connections?kind=mcp`, undefined)).status).toBe(401);
    expect((await call("GET", `/vault/${ORG}/connections?kind=nope`, bearer)).status).toBe(400);
    expect((await call("PUT", `/vault/${ORG}/connections/tripo`, bearer, addBody("none"))).status).toBe(400);
    expect((await call("PUT", TRIPO_PATH, bearer, { ...addBody("none"), authKind: "magic" })).status).toBe(400);
    expect((await call("PUT", TRIPO_PATH, bearer, { ...addBody("none"), url: "http://msapi.tripo3d.ai/mcp" })).status).toBe(400);
    const forged = await call("POST", `/vault/${ORG}/connections/grant`, bearer, {
      id: TRIPO,
      deviceId: "laptop-never-enrolled",
      ts: Date.now(),
      sig: "c2ln"
    });
    expect(forged.status).toBeGreaterThanOrEqual(400);
    expect(forged.status).toBeLessThan(500);
    expect((await call("GET", `/vault/${ORG}/nope`, bearer)).status).toBe(404);
  });

  it("answers 503, not a bare 404, when this deployment has no VAULT binding", async () => {
    const url = new URL(`https://edge.test/vault/${ORG}/connections?kind=mcp`);
    const res = await handleVaultRoute(new Request(url), {}, { userId: "u", orgId: ORG }, url);
    expect(res?.status).toBe(503);
    expect(await res?.json()).toMatchObject({ error: "unavailable" });
    const other = new URL("https://edge.test/registry/org1/rows");
    expect(await handleVaultRoute(new Request(other), {}, { userId: "u", orgId: ORG }, other)).toBeUndefined();
  });
});
