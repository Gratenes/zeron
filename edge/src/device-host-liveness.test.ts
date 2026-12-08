import { describe, expect, it } from "vitest";
import { hostLivenessMs, pickLiveHost } from "./device-room";

describe("device-room host selection", () => {
  const NOW = 1_000_000_000_000;
  const fresh = NOW - 10_000;
  const corpse = NOW - 10 * 60_000;

  it("prefers the live host over an older corpse listed first", () => {
    expect(
      pickLiveHost(
        [
          { ws: "corpse", lastSeenAt: corpse },
          { ws: "live", lastSeenAt: fresh }
        ],
        NOW
      )
    ).toBe("live");
  });

  it("still finds the live host when the corpse is listed last", () => {
    expect(
      pickLiveHost(
        [
          { ws: "live", lastSeenAt: fresh },
          { ws: "corpse", lastSeenAt: corpse }
        ],
        NOW
      )
    ).toBe("live");
  });

  it("picks the freshest of several live hosts", () => {
    expect(
      pickLiveHost(
        [
          { ws: "older", lastSeenAt: NOW - 40_000 },
          { ws: "newest", lastSeenAt: NOW - 1_000 },
          { ws: "middle", lastSeenAt: NOW - 20_000 }
        ],
        NOW
      )
    ).toBe("newest");
  });

  it("reports no host when every socket is stale — clients get host_offline", () => {
    expect(
      pickLiveHost(
        [
          { ws: "corpse-a", lastSeenAt: corpse },
          { ws: "corpse-b", lastSeenAt: NOW - 76_000 }
        ],
        NOW
      )
    ).toBeUndefined();
  });

  it("treats a socket attached before this deploy (no timestamps) as dead", () => {
    expect(pickLiveHost([{ ws: "legacy", lastSeenAt: 0 }], NOW)).toBeUndefined();
  });

  it("keeps a just-joined host that has not pinged yet", () => {
    expect(pickLiveHost([{ ws: "joining", lastSeenAt: NOW }], NOW)).toBe("joining");
  });

  it("has no host in an empty room", () => {
    expect(pickLiveHost([], NOW)).toBeUndefined();
  });

  it("skips the socket whose close is being handled", () => {
    expect(
      pickLiveHost([{ ws: "leaving", lastSeenAt: fresh }], NOW, "leaving")
    ).toBeUndefined();
  });

  it("still finds a successor when the departing socket is excluded", () => {
    expect(
      pickLiveHost(
        [
          { ws: "leaving", lastSeenAt: NOW },
          { ws: "successor", lastSeenAt: fresh }
        ],
        NOW,
        "leaving"
      )
    ).toBe("successor");
  });

  it("keeps routing to a phone that pings seldom for three of its intervals", () => {
    expect(hostLivenessMs(undefined)).toBe(75_000);
    expect(hostLivenessMs(10_000)).toBe(75_000); // never shorter than the usual window
    expect(hostLivenessMs(60_000)).toBe(180_000);
    expect(hostLivenessMs(9_999_999)).toBe(900_000); // a declared interval is capped at 5 minutes
    const phone = (silentMs: number) =>
      pickLiveHost([{ ws: "phone", lastSeenAt: NOW - silentMs, livenessMs: hostLivenessMs(60_000) }], NOW);
    expect(phone(150_000)).toBe("phone");
    expect(phone(181_000)).toBeUndefined();
  });
});
