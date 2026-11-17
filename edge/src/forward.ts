/**
 * Forwarding into Durable Objects. DOs trust the identity headers stamped
 * here blindly — they are only reachable through the Worker (design §2: "DO
 * never sees an unauthenticated frame") — so every Worker-controlled header
 * is cleared from the inbound request before the verified values are set.
 * (Moved out of index.ts unchanged, as upstream did, so the workerd tests can
 * run the real thing: index.ts loads loro's WASM, which that tier can't.)
 */
import { AUTH_USER_HEADER, CALLER_DEVICE_HEADER, ROOM_KIND_HEADER } from "./env";

/** Forward into a DO with the verified user stamped on the request. */
export const forward = (
  ns: DurableObjectNamespace,
  name: string,
  request: Request,
  userId: string,
  path: string,
  search?: string,
  roomKind?: "workspace",
  callerDevice?: string
): Promise<Response> => {
  const stub = ns.get(ns.idFromName(name));
  const url = new URL(request.url);
  url.pathname = path;
  if (search !== undefined) url.search = search;
  const headers = new Headers(request.headers);
  // room-kind is a Worker-controlled signal (the DO relaxes owner gating for
  // workspace rooms): clear any inbound value so only the explicit set below —
  // reached solely on workspace forwards, after the org-membership check —
  // can assert it. Do not drop this line; passthrough would let a caller
  // choose their own room kind.
  headers.delete(ROOM_KIND_HEADER);
  // And the calling device: only a dial the Worker verified (device-link.ts).
  headers.delete(CALLER_DEVICE_HEADER);
  headers.set(AUTH_USER_HEADER, userId);
  if (callerDevice) headers.set(CALLER_DEVICE_HEADER, callerDevice);
  if (roomKind) headers.set(ROOM_KIND_HEADER, roomKind);
  return stub.fetch(new Request(url.toString(), { ...requestInit(request), headers }));
};

const requestInit = (request: Request): RequestInit => ({
  method: request.method,
  body: request.body
});
