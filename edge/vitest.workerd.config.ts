import { kCurrentWorker } from "miniflare";
import { defineConfig } from "vitest/config";
import { cloudflareTest } from "@cloudflare/vitest-pool-workers";

// A throwaway, test-only KEK (base64 of 32 bytes) for the in-process vault.
const TEST_VAULT_KEK = "emVyb24tdmF1bHQtd29ya2VyZC10ZXN0LWtlay0zMmI=";

// Runtime-real test tier: runs inside actual workerd via
// @cloudflare/vitest-pool-workers, against a real SQLite-backed Durable
// Object, so platform limits like the ~2MB SQLITE_TOOBIG row cap (the
// 2026-08-05 whale sync freeze) are the runtime's own, not FakeSql constants.
// `npm run test:workerd`.
//
// loro-wasm does NOT work in this tier: the pool's test runner evaluates
// modules where wasm codegen is disallowed, while a real worker compiles the
// base64-inlined module at startup (deployed edge and `wrangler dev` are
// fine). loro-on-workerd coverage lives in the wrangler-dev scripts
// (scripts/whale-check.mjs, scripts/fold-check.mjs).
export default defineConfig({
  plugins: [
    cloudflareTest({
      main: "./test/workerd/fixture.ts",
      miniflare: {
        compatibilityDate: "2026-07-01",
        r2Buckets: ["BLOBS"],
        durableObjects: {
          DEVICE_ROOMS: { className: "DeviceRoom", useSQLite: true },
          TEST_LOG: { className: "TestLogRoom", useSQLite: true },
          CHAT_ROOMS: { className: "ChatRoom", useSQLite: true },
          PREVIEW_ROOMS: { className: "PreviewRoom", useSQLite: true },
          REGISTRY_ROOMS: { className: "RegistryRoom", useSQLite: true },
          KEY_DIRECTORY: { className: "KeyDirectory", useSQLite: true },
          // The real vault (edge/vault), run in this same worker so /vault/*
          // reaches its real Durable Objects over a real service binding.
          VAULT_DEVICES: { className: "VaultDevices", useSQLite: true },
          VAULT_ACCOUNTS: { className: "VaultAccount", useSQLite: true },
          VAULT_CONNECTIONS: { className: "VaultConnections", useSQLite: true }
        },
        serviceBindings: {
          VAULT: { name: kCurrentWorker, entrypoint: "VaultApi" }
        },
        bindings: { AUTH_MODE: "dev", WORKOS_CLIENT_ID: "test-only", VAULT_KEK: TEST_VAULT_KEK }
      }
    })
  ],
  resolve: {
    // Mirror wrangler.jsonc: workerd cannot fetch loro's WASM by URL; the
    // base64 entry inlines it.
    alias: { "loro-crdt": "loro-crdt/base64" }
  },
  test: {
    include: ["test/workerd/**/*.test.ts"]
  }
});
