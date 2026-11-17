/**
 * Which device a relayed request comes from (device-link.ts, R14): the edge
 * stamps `fromDevice` on a client's frames only when the dial proved its
 * device with its registered plugin key, and never relays a `fromDevice` a
 * client wrote itself. Upstream's test, minus its runner-bearer case (this
 * edge has none), against KEY_DIRECTORY, plus the key routes and step-up.
 */
import { SELF, env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { b64urlEncode } from "../../src/cloud/crypto";
import { deviceLinkMessage, MAX_SKEW_MS } from "../../src/device-link";
import { decodeDeviceFrame, encodeDeviceFrame, type DeviceFrameHeader } from "../../src/device-room";
import { PLUGIN_KEY_PROOF_PREFIX } from "../../src/plugin-keys";
import { MAX_LIVE_STEP_UPS, STEP_UP_TTL_MS, newStepUpToken, stepUpHash } from "../../src/step-up";

const directory = () => env.KEY_DIRECTORY.get(env.KEY_DIRECTORY.idFromName("keys1"));
const rand = () => crypto.randomUUID().replaceAll("-", "").slice(0, 12);

interface Signer {
  readonly key: string;
  sign(message: string): Promise<string>;
}
const newSigner = async (): Promise<Signer> => {
  const pair = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])) as CryptoKeyPair;
  const key = b64urlEncode(new Uint8Array((await crypto.subtle.exportKey("raw", pair.publicKey)) as ArrayBuffer));
  return {
    key,
    sign: async (m) => b64urlEncode(new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, pair.privateKey, new TextEncoder().encode(m))))
  };
};

/** `signer`'s key registered for `userId` from `deviceId` (with a ticket). */
const registered = async (userId: string, deviceId: string): Promise<Signer> => {
  const signer = await newSigner();
  const token = newStepUpToken();
  await directory().issueStepUp(userId, (await stepUpHash(token))!, STEP_UP_TTL_MS, MAX_LIVE_STEP_UPS);
  const res = await SELF.fetch("https://edge.test/plugin-keys", {
    method: "POST",
    headers: { authorization: `Bearer ${userId}`, "content-type": "application/json" },
    body: JSON.stringify({ key: signer.key, deviceId, proof: await signer.sign(PLUGIN_KEY_PROOF_PREFIX + signer.key), stepUp: token })
  });
  expect(res.status).toBe(201);
  return signer;
};

const dial = (bearer: string, target: string, query: string) =>
  SELF.fetch(`https://edge.test/device/${target}/ws?${query}`, { headers: { authorization: `Bearer ${bearer}`, upgrade: "websocket" } });

/** The proof query a device makes for dialing `target` as `connId`. */
const proofQuery = async (signer: Signer, device: string, target: string, connId: string, ts = Date.now(), signedTarget = target) =>
  `callerDevice=${device}&callerKey=${signer.key}&callerTs=${ts}&callerProof=${await signer.sign(deviceLinkMessage(signedTarget, connId, ts))}`;

/** A host for `target` that records the headers of what reaches it. */
const host = async (owner: string, target: string) => {
  const res = await dial(owner, target, "role=host");
  expect(res.status).toBe(101);
  const ws = res.webSocket!;
  ws.accept();
  ws.binaryType = "arraybuffer";
  const seen: DeviceFrameHeader[] = [];
  ws.addEventListener("message", (e) => seen.push(decodeDeviceFrame(new Uint8Array(e.data as ArrayBuffer)).header));
  return { ws, seen };
};

/** Dial as a client, send one frame whose own header claims `forged`, and
 * answer the header the host got. */
const relayed = async (bearer: string, target: string, query: string, h: Awaited<ReturnType<typeof host>>, connId: string) => {
  const res = await dial(bearer, target, `role=client&connId=${connId}&${query}`);
  expect(res.status).toBe(101);
  const ws = res.webSocket!;
  ws.accept();
  ws.send(encodeDeviceFrame({ s: `s-${connId}`, k: "rpc", from: "someone-else", fromDevice: "forged" } as DeviceFrameHeader, new Uint8Array([1])));
  await expect.poll(() => h.seen.find((f) => f.s === `s-${connId}`)).toBeDefined();
  ws.close();
  return { header: h.seen.find((f) => f.s === `s-${connId}`)!, stamped: res.headers.get("x-zeron-caller-device") };
};

describe("relay device stamp", () => {
  it("stamps a dial that proves its device, and never relays a device a client wrote", async () => {
    const owner = `user_${rand()}`;
    const target = `desk-${rand()}`;
    const laptop = await registered(owner, "laptop-1");
    const h = await host(owner, target);

    const good = await relayed(owner, target, await proofQuery(laptop, "laptop-1", target, "c-good"), h, "c-good");
    expect(good.stamped).toBe("laptop-1");
    expect(good.header).toEqual({ s: "s-c-good", k: "rpc", from: "c-good", fromDevice: "laptop-1" });

    // No proof: connected, but nothing stamped, and the forged field dropped.
    const bare = await relayed(owner, target, "callerDevice=laptop-1", h, "c-bare");
    expect(bare.stamped).toBeNull();
    expect(bare.header).toEqual({ s: "s-c-bare", k: "rpc", from: "c-bare" });
    h.ws.close();
  });

  it("leaves a dial unstamped when its proof doesn't hold", async () => {
    const owner = `user_${rand()}`;
    const target = `desk-${rand()}`;
    const laptop = await registered(owner, "laptop-1");
    const stranger = `user_${rand()}`;
    const theirs = await registered(stranger, "laptop-1");
    const revoked = await registered(owner, "old-laptop");
    await SELF.fetch(`https://edge.test/plugin-keys/${revoked.key}`, { method: "DELETE", headers: { authorization: `Bearer ${owner}` } });
    const h = await host(owner, target);
    const cases: [string, string, string][] = [
      ["another device's id", "c1", await proofQuery(laptop, "phone-2", target, "c1")],
      ["signed for another room", "c2", await proofQuery(laptop, "laptop-1", target, "c2", Date.now(), "elsewhere")],
      ["signed for another conn", "c3", await proofQuery(laptop, "laptop-1", target, "other-conn")],
      ["stale", "c4", await proofQuery(laptop, "laptop-1", target, "c4", Date.now() - MAX_SKEW_MS - 60_000)],
      ["someone else's key", "c5", await proofQuery(theirs, "laptop-1", target, "c5")],
      ["a revoked key", "c6", await proofQuery(revoked, "old-laptop", target, "c6")],
      ["a bad signature", "c7", (await proofQuery(laptop, "laptop-1", target, "c7")).replace(/callerProof=[A-Za-z0-9_-]+/, `callerProof=${"A".repeat(86)}`)]
    ];
    for (const [label, connId, query] of cases) {
      const { header, stamped } = await relayed(owner, target, query, h, connId);
      expect(stamped, label).toBeNull();
      expect(header.fromDevice, label).toBeUndefined();
    }
    h.ws.close();
  });

  it("can't reach another user's device room, proof or not", async () => {
    const owner = `user_${rand()}`;
    const target = `desk-${rand()}`;
    const h = await host(owner, target);
    const intruder = `user_${rand()}`;
    const theirKey = await registered(intruder, "laptop-x");
    expect((await dial(intruder, target, `role=client&connId=cx&${await proofQuery(theirKey, "laptop-x", target, "cx")}`)).status).toBe(403);
    h.ws.close();
  });

  it("never takes a device from a header the client sent itself", async () => {
    const owner = `user_${rand()}`;
    const target = `desk-${rand()}`;
    const h = await host(owner, target);
    const res = await SELF.fetch(`https://edge.test/device/${target}/ws?role=client&connId=c-forge`, {
      headers: { authorization: `Bearer ${owner}`, upgrade: "websocket", "x-zeron-caller-device": "forged" }
    });
    expect(res.status).toBe(101);
    expect(res.headers.get("x-zeron-caller-device")).toBeNull();
    const ws = res.webSocket!;
    ws.accept();
    ws.send(encodeDeviceFrame({ s: "s-forge", k: "rpc" }, new Uint8Array([1])));
    await expect.poll(() => h.seen.find((f) => f.s === "s-forge")).toBeDefined();
    expect(h.seen.find((f) => f.s === "s-forge")).toEqual({ s: "s-forge", k: "rpc", from: "c-forge" });
    ws.close();
    h.ws.close();
  });

  it("never stamps a host's own dial", async () => {
    const owner = `user_${rand()}`;
    const target = `desk-${rand()}`;
    const laptop = await registered(owner, "laptop-1");
    const res = await dial(owner, target, `role=host&${await proofQuery(laptop, "laptop-1", target, "h1")}`);
    expect(res.status).toBe(101);
    expect(res.headers.get("x-zeron-caller-device")).toBeNull();
    res.webSocket!.accept();
    res.webSocket!.close();
  });
});

describe("/plugin-keys and step-up", () => {
  const post = (userId: string, signer: Signer, deviceId: string | null, stepUp?: string) =>
    signer.sign(PLUGIN_KEY_PROOF_PREFIX + signer.key).then((proof) =>
      SELF.fetch("https://edge.test/plugin-keys", {
        method: "POST",
        headers: { authorization: `Bearer ${userId}`, "content-type": "application/json" },
        body: JSON.stringify({ key: signer.key, deviceId, proof, ...(stepUp ? { stepUp } : {}) })
      })
    );
  const ticket = async (userId: string) => {
    const token = newStepUpToken();
    await directory().issueStepUp(userId, (await stepUpHash(token))!, STEP_UP_TTL_MS, MAX_LIVE_STEP_UPS);
    return token;
  };

  it("won't bind a new key on a bearer alone, and a ticket is single use", async () => {
    const user = `user_${rand()}`;
    const signer = await newSigner();
    const bare = await post(user, signer, "laptop-1");
    expect(bare.status).toBe(403);
    expect((await bare.json()) as { error: string }).toMatchObject({ error: "step_up_required" });
    const token = await ticket(user);
    expect((await post(user, signer, "laptop-1", token)).status).toBe(201);
    // The same key again needs no ticket (a retried registration)...
    expect((await post(user, signer, "laptop-1")).status).toBe(201);
    // ...but a second new key can't reuse the spent one.
    expect((await post(user, await newSigner(), "laptop-2", token)).status).toBe(403);
  });

  it("won't take a ticket of someone else's sign-in", async () => {
    const [a, b] = [`user_${rand()}`, `user_${rand()}`];
    expect((await post(b, await newSigner(), "d", await ticket(a))).status).toBe(403);
  });

  it("refuses a bad proof, and a key another account holds", async () => {
    const [a, b] = [`user_${rand()}`, `user_${rand()}`];
    const signer = await registered(a, "laptop-1");
    const other = await newSigner();
    const forged = await SELF.fetch("https://edge.test/plugin-keys", {
      method: "POST",
      headers: { authorization: `Bearer ${b}`, "content-type": "application/json" },
      body: JSON.stringify({ key: other.key, deviceId: "d", proof: await signer.sign(PLUGIN_KEY_PROOF_PREFIX + other.key), stepUp: await ticket(b) })
    });
    expect(forged.status).toBe(400);
    expect((await post(b, signer, "laptop-1", await ticket(b))).status).toBe(409);
  });

  it("answers the owner's lookups and list, hides it from others, and revoke acts at once", async () => {
    const [a, b] = [`user_${rand()}`, `user_${rand()}`];
    const signer = await registered(a, "laptop-1");
    const get = (user: string, path: string) => SELF.fetch(`https://edge.test/plugin-keys${path}`, { headers: { authorization: `Bearer ${user}` } });
    const mine = (await (await get(a, `/${signer.key}`)).json()) as { mine: boolean; verified: boolean; revoked: boolean; username: string | null };
    expect(mine).toMatchObject({ mine: true, verified: false, revoked: false, username: null });
    expect((await get(b, `/${signer.key}`)).status).toBe(404);
    const list = (await (await get(a, "")).json()) as { keys: { key: string; deviceId: string }[]; now: number };
    expect(list.keys.map((k) => [k.key, k.deviceId])).toEqual([[signer.key, "laptop-1"]]);
    expect(((await (await get(b, "")).json()) as { keys: unknown[] }).keys).toEqual([]);
    expect((await SELF.fetch(`https://edge.test/plugin-keys/${signer.key}`, { method: "DELETE", headers: { authorization: `Bearer ${b}` } })).status).toBe(404);
    expect((await SELF.fetch(`https://edge.test/plugin-keys/${signer.key}`, { method: "DELETE", headers: { authorization: `Bearer ${a}` } })).status).toBe(200);
    expect(((await (await get(a, `/${signer.key}`)).json()) as { revoked: boolean }).revoked).toBe(true);
    // A revoked key stays revoked, and the engine is told so.
    expect((await post(a, signer, "laptop-1")).status).toBe(409);
  });
});
