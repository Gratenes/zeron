import { chatRoute } from "../../src/chat-route";
import { previewRoute } from "../../src/preview-route";
import { authenticate } from "../../src/auth";
import { dialDeviceRoom } from "../../src/device-link";
import type { Env } from "../../src/env";
import { handlePluginKeyRoute } from "../../src/plugin-keys";
export { DeviceRoom } from "../../src/device-room";
export { ChatRoom } from "../../src/chat-room";
export { PreviewRoom } from "../../src/preview-room";
export { RegistryRoom } from "../../src/registry-room";
export { KeyDirectory } from "../../src/key-directory";
export { VaultApi, VaultAccount, VaultConnections, VaultDevices } from "../../vault/src/index";
import { handleVaultRoute } from "../../src/vault-routes";
import { DurableObject } from "cloudflare:workers";

/** Bare SQLite-backed DO; tests reach its real `ctx.storage.sql` via
 * `runInDurableObject` (the cloudflare-os TEST_OVERSEER pattern). */
export class TestLogRoom extends DurableObject {}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    // The production routing seam for what these tests drive (index.ts order:
    // bearer gate, /plugin-keys, preview, /device/:id/ws), through the real
    // `forward`, without loading the session-room WASM this tier can't.
    // AUTH_MODE=dev (vitest.workerd.config.ts): bearer == user id, or user@org.
    const url = new URL(request.url);
    const auth = await authenticate(env, request);
    if (!auth) return new Response("Unauthorized", { status: 401 });
    const pluginKeys = await handlePluginKeyRoute(request, env, auth, url);
    if (pluginKeys) return pluginKeys;
    const vaultRouted = await handleVaultRoute(request, env, auth, url);
    if (vaultRouted) return vaultRouted;
    const parts = url.pathname.split("/").filter(Boolean);
    if (parts[0] === "device" && parts[1] && parts[2] === "ws" && /^[A-Za-z0-9_-]{1,128}$/.test(parts[1])) {
      return dialDeviceRoom(env, auth, request, url, parts[1]);
    }
    const chat = chatRoute(request, env, auth.userId);
    if (chat) return chat;
    return previewRoute(request, env, auth) ?? new Response("test fixture", { status: 404 });
  }
};
