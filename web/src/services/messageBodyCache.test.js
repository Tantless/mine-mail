import { describe, expect, it } from "vitest";
import {
  bodySnapshot,
  createBoundedBodyCache,
  mailboxSummarySnapshot,
} from "./messageBodyCache.js";

describe("message body cache", () => {
  it("evicts least-recently-used bodies by entry and byte limits", () => {
    const cache = createBoundedBodyCache({ maxEntries: 2, maxBytes: 64 });
    expect(cache.set("a", { body_text: "aaaa" })).toBe(true);
    expect(cache.set("b", { body_text: "bbbb" })).toBe(true);
    expect(cache.get("a")).toEqual({ body_text: "aaaa" });

    expect(cache.set("c", { body_text: "cccc" })).toBe(true);
    expect(cache.get("b")).toBeUndefined();
    expect(cache.get("a")).toEqual({ body_text: "aaaa" });
    expect(cache.get("c")).toEqual({ body_text: "cccc" });
    expect(cache.bytes).toBeLessThanOrEqual(64);
  });

  it("does not retain a body larger than the complete cache budget", () => {
    const cache = createBoundedBodyCache({ maxEntries: 4, maxBytes: 8 });
    expect(cache.set("large", { body_text: "too large" })).toBe(false);
    expect(cache.size).toBe(0);
    expect(cache.bytes).toBe(0);
  });

  it("retires all cached bodies owned by a removed account", () => {
    const cache = createBoundedBodyCache({ maxEntries: 4, maxBytes: 256 });
    cache.set("account-a:message:1", { body_text: "first" });
    cache.set("account-a:message:2", { body_text: "second" });
    cache.set("account-b:message:3", { body_text: "third" });

    cache.deletePrefix("account-a:");

    expect(cache.get("account-a:message:1")).toBeUndefined();
    expect(cache.get("account-a:message:2")).toBeUndefined();
    expect(cache.get("account-b:message:3")).toEqual({ body_text: "third" });
  });

  it("keeps body payloads out of list summaries", () => {
    const message = {
      id: "message-id",
      subject: "subject",
      body_text: "plain",
      body_html: "<p>html</p>",
      body_segments: [{ content: "plain" }],
      body_html_available: true,
      body_html_loaded: true,
      has_remote_images: true,
      attachments: [{ id: "attachment" }],
      attachment_names: ["attachment.txt"],
      body_fetched: true,
    };

    expect(bodySnapshot(message).body_text).toBe("plain");
    expect(mailboxSummarySnapshot(message)).toEqual({
      id: "message-id",
      subject: "subject",
      body_html_available: true,
      attachment_names: ["attachment.txt"],
      body_fetched: true,
    });
  });
});
